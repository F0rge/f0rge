import { Migration } from "@medusajs/framework/mikro-orm/migrations";

// Requests that existed before this migration carry the migration time, not their real request time.
export class Migration20261217120000 extends Migration {
  override async up(): Promise<void> {
    this.addSql("ALTER TABLE storefront_stock_alert ADD COLUMN IF NOT EXISTS requested_at timestamptz NOT NULL DEFAULT now()");
  }

  override async down(): Promise<void> {
    this.addSql("ALTER TABLE storefront_stock_alert DROP COLUMN IF EXISTS requested_at");
  }
}
