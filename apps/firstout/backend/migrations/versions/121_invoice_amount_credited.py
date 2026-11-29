"""Credit notes reduce what is left to collect on their invoice.

Revision ID: 121_invoice_amount_credited
Revises: 120_sku_catalogue_lists

Additive (P-020): ``tax_invoices.amount_credited`` has a server default of 0, so the
previous release keeps inserting invoices, and ``payment_status`` keeps its three values.

Per team, with ``app.tenant_id`` set so it reaches rows when RLS is forced for the
non-superuser migration owner, the backfill:

1. takes verified Storefront refunds already paid back through receivables off the
   invoice's ``amount_paid`` (never below zero). Such a refund's journal
   (``ops_commerce_refunds.financial_journal_id``) debits account 1200; the invoice is the
   refund's sales order's ``invoice_id``. Refund journals are never voided (only manual
   journals can be), but only posted ones count;
2. copies each book credit note's total onto its invoice (``credit_notes`` has one row
   per invoice; Cin7 ``archive_credit_notes`` reference no invoice and post nothing);
3. recomputes ``payment_status`` for the invoices touched by 1 or 2 with
   ``settlement.invoice_settlement_status``.

Downgrade adds those refunds back to ``amount_paid``, puts ``payment_status`` back to the
payments-only rule on the same invoices and drops the column.
"""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "121_invoice_amount_credited"
down_revision = "120_sku_catalogue_lists"
branch_labels = None
depends_on = None

# Receivables paid back per invoice by verified Storefront refunds, for the loop's team.
_REFUNDED = """SELECT so.invoice_id, sum(jl.debit_zar - jl.credit_zar) AS amount
    FROM ops_commerce_refunds r
    JOIN sales_orders so ON so.id = r.sales_order_id AND so.team_id = team
    JOIN journal_entries je
        ON je.id = r.financial_journal_id AND je.team_id = team AND je.status = 'posted'
    JOIN journal_lines jl ON jl.entry_id = je.id AND jl.team_id = team
    JOIN accounts a ON a.id = jl.account_id AND a.team_id = team AND a.code = '1200'
    WHERE r.team_id = team AND so.invoice_id IS NOT NULL
    GROUP BY so.invoice_id
    HAVING sum(jl.debit_zar - jl.credit_zar) <> 0"""

# Invoices whose status this revision recomputes, in either direction.
_TOUCHED = f"(amount_credited <> 0 OR id IN (SELECT invoice_id FROM ({_REFUNDED}) refunded))"


def _per_team(*statements: str) -> None:
    # Filter by team as well: without forced RLS the policy does not narrow rows.
    body = ";\n".join(statements)
    op.execute(f"""DO $$
    DECLARE team uuid;
    BEGIN
        FOR team IN SELECT id FROM teams LOOP
            PERFORM set_config('app.tenant_id', team::text, true);
            {body};
        END LOOP;
        PERFORM set_config('app.tenant_id', '', true);
    END $$""")


def upgrade() -> None:
    op.add_column(
        "tax_invoices",
        sa.Column(
            "amount_credited", sa.Numeric(14, 2), nullable=False, server_default=sa.text("0")
        ),
    )
    _per_team(
        # ponytail: clamped at zero, so downgrade over-restores a row whose refunds exceeded
        # its amount_paid (none are expected). The owner's read-only checks for such rows are
        # in Firstout ADR 0007 (docs/adr/0007-credit-notes-settle-the-invoice-balance.md) and
        # the pull request.
        f"""UPDATE tax_invoices AS ti
            SET amount_paid = greatest(ti.amount_paid - refunded.amount, 0)
            FROM ({_REFUNDED}) AS refunded
            WHERE ti.id = refunded.invoice_id AND ti.team_id = team""",
        """UPDATE tax_invoices AS ti SET amount_credited = cn.total_inc_vat
            FROM credit_notes AS cn
            WHERE cn.invoice_id = ti.id AND cn.team_id = team AND ti.team_id = team""",
        # Frozen SQL copy of settlement.invoice_settlement_status (cents, half away from zero).
        f"""UPDATE tax_invoices
            SET payment_status = CASE
                WHEN amount_credited > 0
                    AND round(total_inc_vat, 2) - amount_credited <= 0 THEN 'paid'
                WHEN round(amount_paid, 2) <= 0 THEN 'unpaid'
                WHEN round(amount_paid, 2)
                    >= round(total_inc_vat, 2) - amount_credited THEN 'paid'
                ELSE 'partially_paid'
            END
            WHERE team_id = team AND {_TOUCHED}""",
    )


def downgrade() -> None:
    _per_team(
        f"""UPDATE tax_invoices AS ti
            SET amount_paid = ti.amount_paid + refunded.amount
            FROM ({_REFUNDED}) AS refunded
            WHERE ti.id = refunded.invoice_id AND ti.team_id = team""",
        # Frozen SQL copy of settlement.settlement_status, the rule before this revision.
        f"""UPDATE tax_invoices
            SET payment_status = CASE
                WHEN round(amount_paid, 2) <= 0 THEN 'unpaid'
                WHEN round(amount_paid, 2) >= round(total_inc_vat, 2) THEN 'paid'
                ELSE 'partially_paid'
            END
            WHERE team_id = team AND {_TOUCHED}""",
    )
    # The updates queue deferred tenant-FK checks (sales_orders -> tax_invoices); fire them
    # now, or ALTER TABLE refuses with "pending trigger events".
    op.execute("SET CONSTRAINTS ALL IMMEDIATE")
    op.drop_column("tax_invoices", "amount_credited")
