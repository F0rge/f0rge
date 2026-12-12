"""Allocate one payment across documents and hold customer money on account."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op
from sqlalchemy.dialects.postgresql import UUID

revision = "151_payment_allocations"
down_revision = "150_payment_bank_account"
branch_labels = None
depends_on = None

_TENANT_VALUE = "NULLIF(current_setting('app.tenant_id', true), '')::uuid"
_LEGACY_TARGET = (
    "(direction = 'in' AND invoice_id IS NOT NULL AND bill_id IS NULL) OR "
    "(direction = 'out' AND bill_id IS NOT NULL AND invoice_id IS NULL)"
)


def upgrade() -> None:
    for table in ("payments", "suppliers"):
        op.create_unique_constraint(f"uq_{table}_team_id_id", table, ["team_id", "id"])
    for party in ("customer", "supplier"):
        column = f"{party}_id"
        op.add_column("payments", sa.Column(column, UUID(as_uuid=True)))
        op.create_index(f"ix_payments_{column}", "payments", [column])
        op.create_foreign_key(
            f"fk_payments_{party}_tenant",
            "payments",
            f"{party}s",
            ["team_id", column],
            ["team_id", "id"],
        )
    op.drop_constraint("ck_payments_direction_target", "payments", type_="check")
    op.create_check_constraint(
        "ck_payments_direction_target",
        "payments",
        "(direction = 'in' AND bill_id IS NULL AND supplier_id IS NULL "
        "AND (invoice_id IS NULL) <> (customer_id IS NULL)) OR "
        "(direction = 'out' AND invoice_id IS NULL AND customer_id IS NULL "
        "AND (bill_id IS NULL) <> (supplier_id IS NULL))",
    )
    op.create_table(
        "payment_allocations",
        sa.Column("id", UUID(as_uuid=True), primary_key=True),
        sa.Column(
            "team_id",
            UUID(as_uuid=True),
            sa.ForeignKey("teams.id", ondelete="RESTRICT"),
            nullable=False,
            server_default=sa.text(_TENANT_VALUE),
        ),
        sa.Column("payment_id", UUID(as_uuid=True), nullable=False),
        sa.Column("invoice_id", UUID(as_uuid=True)),
        sa.Column("bill_id", UUID(as_uuid=True)),
        sa.Column("amount", sa.Numeric(14, 2), nullable=False),
        sa.Column("amount_zar", sa.Numeric(14, 2), nullable=False),
        sa.Column("cleared_zar", sa.Numeric(14, 2), nullable=False),
        sa.Column("applied_on", sa.Date()),
        sa.Column("reversed_at", sa.DateTime(timezone=True)),
        sa.ForeignKeyConstraint(
            ["team_id", "payment_id"],
            ["payments.team_id", "payments.id"],
            name="fk_payment_allocations_payment_tenant",
        ),
        sa.ForeignKeyConstraint(
            ["team_id", "invoice_id"],
            ["tax_invoices.team_id", "tax_invoices.id"],
            name="fk_payment_allocations_invoice_tenant",
        ),
        sa.ForeignKeyConstraint(
            ["team_id", "bill_id"],
            ["bills.team_id", "bills.id"],
            name="fk_payment_allocations_bill_tenant",
        ),
        sa.CheckConstraint(
            "(invoice_id IS NULL) <> (bill_id IS NULL)", name="ck_payment_allocations_document"
        ),
        sa.CheckConstraint(
            "amount > 0 AND amount_zar >= 0 AND cleared_zar > 0",
            name="ck_payment_allocations_amount",
        ),
    )
    for column in ("team_id", "payment_id", "invoice_id", "bill_id"):
        op.create_index(f"ix_payment_allocations_{column}", "payment_allocations", [column])
    predicate = f"team_id = {_TENANT_VALUE}"
    op.execute(
        f"CREATE POLICY organisation_isolation ON payment_allocations "
        f"FOR ALL USING ({predicate}) WITH CHECK ({predicate})"
    )
    # Follow the existing isolation stage. The explicit tenant cutover enables
    # every prepared policy together on a single-home installation.
    op.execute("""
        DO $$ BEGIN
            IF EXISTS (
                SELECT 1 FROM pg_class WHERE oid = 'public.roles'::regclass
                AND relrowsecurity AND relforcerowsecurity
            ) THEN
                ALTER TABLE payment_allocations ENABLE ROW LEVEL SECURITY;
                ALTER TABLE payment_allocations FORCE ROW LEVEL SECURITY;
            END IF;
        END $$;
    """)


def downgrade() -> None:
    # The legacy model cannot represent money on account or multi-document payments.
    op.execute("""
        DO $$
        DECLARE tenant uuid;
        BEGIN
            FOR tenant IN SELECT id FROM teams LOOP
                PERFORM set_config('app.tenant_id', tenant::text, true);
                IF EXISTS (
                    SELECT 1 FROM payments
                    WHERE team_id = tenant AND (customer_id IS NOT NULL OR supplier_id IS NOT NULL)
                ) THEN
                    RAISE EXCEPTION 'Cannot downgrade after allocated payments have been recorded';
                END IF;
            END LOOP;
            PERFORM set_config('app.tenant_id', '', true);
        END $$;
    """)
    op.drop_table("payment_allocations")
    op.drop_constraint("ck_payments_direction_target", "payments", type_="check")
    op.create_check_constraint("ck_payments_direction_target", "payments", _LEGACY_TARGET)
    for party in ("customer", "supplier"):
        op.drop_constraint(f"fk_payments_{party}_tenant", "payments", type_="foreignkey")
        op.drop_column("payments", f"{party}_id")
    for table in ("payments", "suppliers"):
        op.drop_constraint(f"uq_{table}_team_id_id", table, type_="unique")
