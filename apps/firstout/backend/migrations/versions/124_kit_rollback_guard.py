"""Refuse stock-unsafe mutations of kit snapshots from a previous Firstout image.

Revision ID: 124_kit_rollback_guard
Revises: 123_sale_kit_holds
"""

from __future__ import annotations

from alembic import op

revision = "124_kit_rollback_guard"
down_revision = "123_sale_kit_holds"
branch_labels = None
depends_on = None

TRIGGERS = (
    ("sales_orders", "UPDATE OF status, invoice_id, hold_stock, location_id"),
    ("sales_order_lines", "UPDATE OF held_qty, hold_location_id, hold_unit_cost_zar"),
    ("laybys", "UPDATE OF status, invoice_id"),
    ("picks", "INSERT OR UPDATE OF status, staging_location_id, invoice_id"),
    ("transfers", "INSERT OR UPDATE OF status, pick_id"),
    ("deliveries", "INSERT"),
    ("stock_return_lines", "INSERT OR UPDATE OF invoice_line_id, return_id"),
    ("stock_returns", "UPDATE OF status, disposition"),
)


def upgrade() -> None:
    op.execute("""
        CREATE FUNCTION firstout_guard_kit_rollback() RETURNS trigger
        LANGUAGE plpgsql
        SET search_path = pg_catalog, public
        AS $$
        DECLARE
            protected boolean := false;
            invoice uuid;
            order_line uuid;
            layby uuid;
        BEGIN
            -- Capability of the running code, not an authorisation bypass.
            -- It is set locally in each snapshot-aware backend transaction.
            IF current_setting('firstout.kit_snapshot_writer', true) = '1' THEN
                RETURN NEW;
            END IF;

            CASE TG_TABLE_NAME
            WHEN 'sales_orders' THEN
                protected := (
                    (NEW.status IS DISTINCT FROM OLD.status
                        AND NEW.status IN ('cancelled', 'invoiced'))
                    OR NEW.invoice_id IS DISTINCT FROM OLD.invoice_id
                    OR NEW.hold_stock IS DISTINCT FROM OLD.hold_stock
                    OR NEW.location_id IS DISTINCT FROM OLD.location_id
                ) AND EXISTS (
                    SELECT 1 FROM sales_order_lines sol
                    WHERE sol.team_id = NEW.team_id AND sol.sales_order_id = NEW.id
                        AND (sol.kit_hold IS NOT NULL OR EXISTS (
                            SELECT 1 FROM picks p
                            WHERE p.team_id = sol.team_id AND p.sales_order_line_id = sol.id
                                AND p.kit_sku_id IS NOT NULL AND p.status IN ('picking', 'staged')
                        ))
                );
            WHEN 'sales_order_lines' THEN
                protected := OLD.kit_hold IS NOT NULL AND (
                    NEW.held_qty IS DISTINCT FROM OLD.held_qty
                    OR NEW.hold_location_id IS DISTINCT FROM OLD.hold_location_id
                    OR NEW.hold_unit_cost_zar IS DISTINCT FROM OLD.hold_unit_cost_zar
                );
            WHEN 'laybys' THEN
                protected := (
                    (NEW.status IS DISTINCT FROM OLD.status
                        AND NEW.status IN ('cancelled', 'completed'))
                    OR NEW.invoice_id IS DISTINCT FROM OLD.invoice_id
                ) AND (
                    EXISTS (
                        SELECT 1 FROM layby_lines
                        WHERE team_id = NEW.team_id AND layby_id = NEW.id AND kit_hold IS NOT NULL
                    )
                    OR EXISTS (
                        SELECT 1 FROM picks p
                        WHERE p.team_id = NEW.team_id AND p.source_type = 'layby'
                            AND p.source_id = NEW.id AND p.kit_sku_id IS NOT NULL
                            AND p.status IN ('picking', 'staged')
                    )
                );
            WHEN 'picks' THEN
                IF TG_OP = 'UPDATE' THEN
                    -- The old till would link this without consuming its components.
                    protected := NEW.source_type = 'till' AND NEW.kit_sku_id IS NOT NULL
                        AND OLD.invoice_id IS NULL AND NEW.invoice_id IS NOT NULL;
                END IF;
                invoice := NEW.invoice_id;
                order_line := NEW.sales_order_line_id;
                IF NEW.source_type = 'layby' THEN
                    layby := NEW.source_id;
                END IF;
            WHEN 'transfers' THEN
                SELECT p.invoice_id, p.sales_order_line_id,
                       CASE WHEN p.source_type = 'layby' THEN p.source_id END
                INTO invoice, order_line, layby
                FROM picks p
                WHERE p.team_id = NEW.team_id AND p.id = NEW.pick_id;
            WHEN 'deliveries' THEN
                invoice := NEW.invoice_id;
                layby := NEW.layby_id;
                protected := EXISTS (
                    SELECT 1 FROM sales_order_lines
                    WHERE team_id = NEW.team_id AND sales_order_id = NEW.sales_order_id
                        AND kit_hold IS NOT NULL
                );
            WHEN 'stock_return_lines' THEN
                protected := EXISTS (
                    SELECT 1 FROM invoice_lines il
                    JOIN stock_returns sr ON sr.team_id = il.team_id AND sr.invoice_id = il.invoice_id
                    WHERE il.team_id = NEW.team_id AND il.id = NEW.invoice_line_id
                        AND sr.id = NEW.return_id AND sr.disposition = 'restock'
                        AND il.kit_fulfillment IS NOT NULL
                );
            WHEN 'stock_returns' THEN
                protected := NEW.disposition = 'restock' AND NEW.status = 'completed' AND EXISTS (
                    SELECT 1 FROM stock_return_lines srl
                    JOIN invoice_lines il ON il.team_id = srl.team_id AND il.id = srl.invoice_line_id
                    WHERE srl.team_id = NEW.team_id AND srl.return_id = NEW.id
                        AND il.kit_fulfillment IS NOT NULL
                );
            END CASE;

            IF protected
                OR (invoice IS NOT NULL AND EXISTS (
                    SELECT 1 FROM invoice_lines
                    WHERE team_id = NEW.team_id AND invoice_id = invoice
                        AND kit_fulfillment IS NOT NULL
                ))
                OR (order_line IS NOT NULL AND EXISTS (
                    SELECT 1 FROM sales_order_lines
                    WHERE team_id = NEW.team_id AND id = order_line AND kit_hold IS NOT NULL
                ))
                OR (layby IS NOT NULL AND EXISTS (
                    SELECT 1 FROM layby_lines
                    WHERE team_id = NEW.team_id AND layby_id = layby AND kit_hold IS NOT NULL
                ))
            THEN
                RAISE EXCEPTION USING
                    ERRCODE = '23514',
                    MESSAGE = 'Kit stock history requires a compatible Firstout release',
                    CONSTRAINT = 'firstout_kit_rollback_guard';
            END IF;
            RETURN NEW;
        END;
        $$;
    """)
    for table, events in TRIGGERS:
        op.execute(
            f"CREATE TRIGGER firstout_kit_rollback_guard BEFORE {events} ON {table} "
            "FOR EACH ROW EXECUTE FUNCTION firstout_guard_kit_rollback()"
        )


def downgrade() -> None:
    for table, _ in TRIGGERS:
        op.execute(f"DROP TRIGGER firstout_kit_rollback_guard ON {table}")
    op.execute("DROP FUNCTION firstout_guard_kit_rollback()")
