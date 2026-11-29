import { Migration } from "@medusajs/framework/mikro-orm/migrations";

export class Migration20261129171000 extends Migration {
  override async up(): Promise<void> {
    this.addSql(`CREATE TABLE storefront_stock_alert (
      id uuid PRIMARY KEY,
      source_sku_id text NOT NULL,
      email text NOT NULL,
      phase text NOT NULL CHECK (phase IN ('confirmation', 'awaiting_confirmation', 'restock', 'delivery_unknown')),
      expires_at timestamptz,
      next_attempt_at timestamptz NOT NULL DEFAULT now(),
      lease_id uuid,
      lease_until timestamptz,
      first_send_at timestamptz,
      message jsonb,
      attempts integer NOT NULL DEFAULT 0,
      UNIQUE (source_sku_id, email)
    )`);
    this.addSql(`CREATE INDEX storefront_stock_alert_due_idx
      ON storefront_stock_alert (next_attempt_at, id) WHERE phase IN ('confirmation','restock')`);
    this.addSql(`CREATE INDEX storefront_stock_alert_expiry_idx
      ON storefront_stock_alert (expires_at) WHERE expires_at IS NOT NULL`);
    this.addSql(`CREATE TABLE storefront_stock_alert_budget (
      bucket text PRIMARY KEY, started_at timestamptz NOT NULL, used integer NOT NULL
    )`);
  }

  override async down(): Promise<void> {
    this.addSql("DROP TABLE storefront_stock_alert_budget");
    this.addSql("DROP TABLE storefront_stock_alert");
  }
}
