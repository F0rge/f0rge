"""Keep the account through which each payment moved."""

from __future__ import annotations

import sqlalchemy as sa
from alembic import op

revision = "150_payment_bank_account"
down_revision = "145_bill_line_account_vat"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column("payments", sa.Column("bank_account_code", sa.String(16)))
    # The original payment journal identifies the account even if it is now archived
    # or unflagged. Reversals and the foreign exchange line are not bank movements.
    op.execute("""
        DO $$
        DECLARE tenant uuid;
        BEGIN
            FOR tenant IN SELECT id FROM teams LOOP
                PERFORM set_config('app.tenant_id', tenant::text, true);
                UPDATE payments p SET bank_account_code = a.code
                FROM journal_entries j
                JOIN journal_lines l ON l.entry_id = j.id AND l.team_id = tenant
                JOIN accounts a ON a.id = l.account_id AND a.team_id = tenant
                WHERE p.team_id = tenant AND j.team_id = tenant
                  AND j.document_type = 'payment' AND j.document_id = p.id
                  AND j.status IN ('posted', 'voided')
                  AND j.source IS DISTINCT FROM 'void'
                  AND a.code <> '6100'
                  AND ((p.direction = 'in' AND l.debit_zar = p.amount_zar)
                    OR (p.direction = 'out' AND l.credit_zar = p.amount_zar));
            END LOOP;
            PERFORM set_config('app.tenant_id', '', true);
        END $$;
    """)


def downgrade() -> None:
    op.drop_column("payments", "bank_account_code")
