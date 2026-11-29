"""Credit notes reduce an invoice's balance and settlement status (model + migration 121)."""

from __future__ import annotations

import uuid
from decimal import Decimal

import pytest
import sqlalchemy as sa
from sqlalchemy.engine import make_url
from sqlalchemy.ext.asyncio import create_async_engine

from app.models.tax_invoice import TaxInvoice, _sync_invoice_payment_status
from app.services.settlement import SettlementStatus
from tests.test_fractional_inventory_migration import migrate

pytestmark = pytest.mark.no_db

BACKFILL_TABLES = (
    "tax_invoices",
    "credit_notes",
    "ops_commerce_refunds",
    "sales_orders",
    "journal_entries",
    "journal_lines",
    "accounts",
)

BEFORE = "120_sku_catalogue_lists"
CREDITED = "121_invoice_amount_credited"
PAID, PART, UNPAID = (
    SettlementStatus.PAID,
    SettlementStatus.PARTIALLY_PAID,
    SettlementStatus.UNPAID,
)

# (total, paid, credited) -> (status, balance)
CASES = {
    "unpaid, full credit": (("115", "0", "115"), (PAID, "0")),
    "unpaid, partial credit": (("115", "0", "15"), (UNPAID, "100")),
    "partial credit, then rest paid": (("115", "100", "15"), (PAID, "0")),
    "part paid, partial credit": (("115", "50", "15"), (PART, "50")),
    "paid, then fully credited": (("115", "115", "115"), (PAID, "-115")),
    "no credit, unpaid": (("115", "0", "0"), (UNPAID, "115")),
    "no credit, part paid": (("115", "50", "0"), (PART, "65")),
    "no credit, paid": (("115", "115", "0"), (PAID, "0")),
    "zero total": (("0", "0", "0"), (UNPAID, "0")),
}


@pytest.mark.parametrize("case", CASES)
def test_status_and_balance_take_credit_notes_off(case):
    (total, paid, credited), (status, balance) = CASES[case]
    invoice = TaxInvoice(
        total_inc_vat=Decimal(total), amount_paid=Decimal(paid), amount_credited=Decimal(credited)
    )
    _sync_invoice_payment_status(None, None, invoice)
    assert invoice.payment_status == status
    assert invoice.balance == Decimal(balance)


def test_balance_is_in_cents_in_python_and_sql():
    # total_inc_vat keeps four decimals; a sub-cent residue is not owing.
    invoice = TaxInvoice(
        total_inc_vat=Decimal("38.3249"), amount_paid=Decimal("0"), amount_credited=Decimal("38.32")
    )
    assert invoice.balance == Decimal("0.00")
    compiled = str(sa.select(TaxInvoice.balance > 0).compile())
    assert "round(" in compiled


def test_new_invoice_without_credit_keeps_payments_rule():
    invoice = TaxInvoice(total_inc_vat=Decimal("115"), amount_paid=Decimal("20"))
    _sync_invoice_payment_status(None, None, invoice)
    assert invoice.payment_status == PART
    assert invoice.balance == Decimal("95")


async def test_121_backfills_each_team_under_forced_rls_and_round_trips(second_postgres_url):
    url = second_postgres_url
    migrate(url, BEFORE)
    admin = create_async_engine(url)
    role = "credit_migration_owner_" + uuid.uuid4().hex[:10]
    password = "synthetic-" + uuid.uuid4().hex
    teams = [uuid.uuid4(), uuid.uuid4()]
    # name -> (total, paid, credit note total or None, payments-only status, status after 121)
    seeds = {
        "full credit": ("115", "0", "115", "unpaid", "paid"),
        "partial credit": ("115", "0", "15", "unpaid", "unpaid"),
        "rest paid": ("115", "100", "15", "partially_paid", "paid"),
        "part paid, part credit": ("115", "50", "15", "partially_paid", "partially_paid"),
        "paid then credited": ("115", "115", "115", "paid", "paid"),
        "no credit": ("115", "50", None, "partially_paid", "partially_paid"),
        # Paid through the Storefront, returned and refunded to the card (Dr 1200).
        "storefront refunded": ("115", "115", "115", "paid", "paid"),
        "storefront part refunded": ("115", "115", "40", "paid", "paid"),
    }
    # Verified refunds whose journal debited 1200, then one still pending (no journal).
    refunds = {"storefront refunded": ("40", "75"), "storefront part refunded": ("40",)}
    refunded_paid = {"storefront refunded": "0", "storefront part refunded": "75"}
    ids = {(team, name): uuid.uuid4() for team in teams for name in seeds}
    try:
        async with admin.begin() as conn:
            for team in teams:
                customer = uuid.uuid4()
                await conn.execute(
                    sa.text("""INSERT INTO teams(id,name,slug,status,created_at,updated_at)
                        VALUES (:id,'Synthetic credit team',:slug,'active',now(),now())"""),
                    {"id": team, "slug": f"credits-{team.hex}"},
                )
                await conn.execute(
                    sa.text("""INSERT INTO customers (id,team_id,name,created_at,updated_at)
                        VALUES (:id,:team,'Synthetic customer',now(),now())"""),
                    {"id": customer, "team": team},
                )
                for name, (total, paid, credit, status, _after) in seeds.items():
                    invoice = ids[(team, name)]
                    await conn.execute(
                        sa.text("""INSERT INTO tax_invoices
                            (id,team_id,invoice_number,customer_id,issue_date,subtotal_ex_vat,
                             vat_amount,total_inc_vat,amount_paid,payment_status,vat_rate,
                             created_at,updated_at)
                            VALUES (:id,:team,:number,:customer,current_date,100,15,:total,
                            :paid,:status,0.15,now(),now())"""),
                        {
                            "id": invoice,
                            "team": team,
                            "number": "INV-" + invoice.hex[:8],
                            "customer": customer,
                            "total": Decimal(total),
                            "paid": Decimal(paid),
                            "status": status,
                        },
                    )
                    if credit is not None:
                        await conn.execute(
                            sa.text("""INSERT INTO credit_notes
                                (id,team_id,credit_note_number,invoice_id,issue_date,
                                 subtotal_ex_vat,vat_amount,total_inc_vat,vat_rate,
                                 created_at,updated_at)
                                VALUES (:id,:team,:number,:invoice,current_date,0,0,:total,
                                0.15,now(),now())"""),
                            {
                                "id": uuid.uuid4(),
                                "team": team,
                                "number": "CN-" + invoice.hex[:8],
                                "invoice": invoice,
                                "total": Decimal(credit),
                            },
                        )
                    if name in refunds:
                        await seed_storefront_refunds(conn, team, customer, invoice, refunds[name])
        async with admin.begin() as conn:
            await conn.execute(
                sa.text(f"CREATE ROLE {role} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '{password}'")
            )
            await conn.execute(sa.text(f"GRANT CREATE, USAGE ON SCHEMA public TO {role}"))
            await conn.execute(sa.text(f"GRANT ALL ON ALL TABLES IN SCHEMA public TO {role}"))
            for table in (*BACKFILL_TABLES, "alembic_version"):
                await conn.execute(sa.text(f"ALTER TABLE {table} OWNER TO {role}"))
            for table in BACKFILL_TABLES:
                await conn.execute(sa.text(f"ALTER TABLE {table} ENABLE ROW LEVEL SECURITY"))
                await conn.execute(sa.text(f"ALTER TABLE {table} FORCE ROW LEVEL SECURITY"))
        owner = make_url(url).set(username=role, password=password)
        owner_url = owner.render_as_string(hide_password=False)

        async def rows():
            async with admin.connect() as conn:
                result = await conn.execute(
                    sa.text(
                        "SELECT id, amount_paid, amount_credited, payment_status FROM tax_invoices"
                    )
                )
                return {row.id: tuple(row[1:]) for row in result}

        def expected(after: bool) -> dict:
            return {
                ids[(team, name)]: (
                    Decimal(refunded_paid.get(name, paid) if after else paid),
                    Decimal(credit or "0"),
                    status_after if after else status,
                )
                for team in teams
                for name, (_t, paid, credit, status, status_after) in seeds.items()
            }

        migrate(owner_url, CREDITED)
        assert await rows() == expected(after=True)
        async with admin.connect() as conn:
            balances = dict(
                (await conn.execute(sa.select(TaxInvoice.id, TaxInvoice.balance))).all()
            )
        assert balances[ids[(teams[0], "paid then credited")]] == Decimal("-115")
        assert balances[ids[(teams[1], "partial credit")]] == Decimal("100")
        for team in teams:
            assert balances[ids[(team, "storefront refunded")]] == 0
            assert balances[ids[(team, "storefront part refunded")]] == 0

        migrate(owner_url, BEFORE, command="downgrade")
        async with admin.connect() as conn:
            restored = {
                row.id: (row.amount_paid, row.payment_status)
                for row in await conn.execute(
                    sa.text("SELECT id, amount_paid, payment_status FROM tax_invoices")
                )
            }
        assert restored == {
            key: (paid, status) for key, (paid, _c, status) in expected(after=False).items()
        }

        migrate(owner_url, CREDITED)
        assert await rows() == expected(after=True)
    finally:
        await admin.dispose()


async def seed_storefront_refunds(conn, team, customer, invoice, amounts):
    """A paid Storefront order invoiced as ``invoice``, with verified refunds of ``amounts``
    each posted Dr 1200 / Cr 1150 (as the refund workflow does), plus one pending refund."""
    accounts = {}
    for code, name in (("1200", "Accounts receivable"), ("1150", "Storefront clearing")):
        accounts[code] = await conn.scalar(
            sa.text("SELECT id FROM accounts WHERE team_id = :team AND code = :code"),
            {"team": team, "code": code},
        )
        if accounts[code] is None:
            accounts[code] = uuid.uuid4()
            await conn.execute(
                sa.text("""INSERT INTO accounts (id,team_id,code,name,type,created_at,updated_at)
                    VALUES (:id,:team,:code,:name,'asset',now(),now())"""),
                {"id": accounts[code], "team": team, "code": code, "name": name},
            )

    async def journal(debit_code, credit_code, amount):
        entry = uuid.uuid4()
        await conn.execute(
            sa.text("""INSERT INTO journal_entries (id,team_id,document_type,document_id,status)
                VALUES (:id,:team,'payment',:id,'posted')"""),
            {"id": entry, "team": team},
        )
        for code, debit, credit in ((debit_code, amount, 0), (credit_code, 0, amount)):
            await conn.execute(
                sa.text("""INSERT INTO journal_lines
                    (id,team_id,entry_id,account_id,debit_zar,credit_zar)
                    VALUES (:id,:team,:entry,:account,:debit,:credit)"""),
                {
                    "id": uuid.uuid4(),
                    "team": team,
                    "entry": entry,
                    "account": accounts[code],
                    "debit": debit,
                    "credit": credit,
                },
            )
        return entry

    order = uuid.uuid4()
    await conn.execute(
        sa.text("""INSERT INTO sales_orders
            (id,team_id,so_number,customer_id,hold_stock,awaiting_stock,status,subtotal_ex_vat,
             vat_amount,total_inc_vat,amount_paid,invoice_id,created_at,updated_at)
            VALUES (:id,:team,:number,:customer,false,false,'invoiced',100,15,115,0,:invoice,
            now(),now())"""),
        {
            "id": order,
            "team": team,
            "number": "SO-" + order.hex[:8],
            "customer": customer,
            "invoice": invoice,
        },
    )
    handoff = uuid.uuid4()
    await conn.execute(
        sa.text("""INSERT INTO ops_commerce_orders
            (id,team_id,company_id,channel,external_order_id,external_payment_id,
             gateway_provider,gateway_reference,currency_code,captured_amount_minor,
             payload_sha256,payload,correlation_id,status,attempt_count,sales_order_id,
             payment_journal_id,created_at,updated_at)
            VALUES (:id,:team,:team,'storefront',:ref,:ref,'paystack',:ref,'ZAR',11500,
            :sha,'{}','corr','imported',0,:order,:payment,now(),now())"""),
        {
            "id": handoff,
            "team": team,
            "ref": "ref-" + handoff.hex[:12],
            "sha": "0" * 64,
            "order": order,
            "payment": await journal("1150", "1200", Decimal("115")),
        },
    )
    for index, amount in enumerate((*amounts, None)):
        await conn.execute(
            sa.text("""INSERT INTO ops_commerce_refunds
                (id,team_id,company_id,handoff_id,sales_order_id,request_origin,
                 idempotency_key,amount_minor,currency_code,allocation,selected_lines,
                 cancel_order,status,signature_verified,sales_order_balance_adjusted,
                 financial_journal_id,created_at,updated_at)
                VALUES (:id,:team,:team,:handoff,:order,'staff',:key,:minor,'ZAR','{}','{}',
                false,:status,true,true,:journal,now(),now())"""),
            {
                "id": uuid.uuid4(),
                "team": team,
                "handoff": handoff,
                "order": order,
                "key": f"refund-{index}",
                "minor": int(Decimal(amount or "10") * 100),
                "status": "succeeded" if amount else "pending",
                "journal": await journal("1200", "1150", Decimal(amount)) if amount else None,
            },
        )
