import { randomUUID } from "node:crypto";
import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys } from "@medusajs/framework/utils";
import knex, { type Knex } from "knex";
import { dispatchStockAlerts } from "../../stock-alerts";
import { claimStockAlerts, confirmStockAlert, countWaitingStockRequests, enrollStockAlert, prepareStockAlertDelivery, settleStockAlert } from "./repository";

// The native Medusa migration must already have run in this disposable database.
const connection = process.env.STOREFRONT_STOCK_ALERT_TEST_DATABASE;
const integration = connection ? describe : describe.skip;
integration("stock alert persistence with concurrent PostgreSQL workers", () => {
  const schema = "alert_test_" + randomUUID().replaceAll("-", "");
  const sku = randomUUID();
  const guest = { sourceSkuId: sku, email: "guest@example.test", verified: false };
  const original = { subject: "Available", html: "<p>Ready</p>", text: "Ready" };
  const container = { resolve: (key: string) => key === ContainerRegistrationKeys.LOGGER ? { warn: jest.fn() } : db } as MedusaContainer;
  let db: Knex;
  let setup: Knex;
  let oldSecret: string | undefined;
  beforeAll(async () => {
    const url = new URL(connection!);
    if (!["127.0.0.1", "localhost", "[::1]"].includes(url.hostname) || url.pathname !== "/stock_alerts_qa") {
      throw new Error("Use the dedicated local stock_alerts_qa database.");
    }
    oldSecret = process.env.STOREFRONT_BFF_SECRET;
    process.env.STOREFRONT_BFF_SECRET = "synthetic-stock-alert-confirmation-secret";
    setup = knex({ client: "pg", connection });
    await setup.schema.createSchema(schema);
    db = knex({ client: "pg", connection, searchPath: [schema] });
    for (const table of ["storefront_stock_alert", "storefront_stock_alert_budget"]) {
      await db.raw("CREATE TABLE ?? (LIKE public.?? INCLUDING ALL)", [table, table]);
    }
  });
  afterAll(async () => {
    if (oldSecret === undefined) delete process.env.STOREFRONT_BFF_SECRET;
    else process.env.STOREFRONT_BFF_SECRET = oldSecret;
    await db?.destroy();
    if (setup) {
      await setup.raw("DROP SCHEMA IF EXISTS ?? CASCADE", [schema]);
      await setup.destroy();
    }
  });
  beforeEach(async () => {
    await db("storefront_stock_alert").delete();
    await db("storefront_stock_alert_budget").delete();
  });
  test("duplicate signups, overlapping workers and repeated confirmations produce one restock email", async () => {
    await Promise.all(Array.from({ length: 6 }, () => enrollStockAlert(container, guest)));
    const claims = (await Promise.all([claimStockAlerts(container, 10), claimStockAlerts(container, 10)])).flat();
    expect(claims).toHaveLength(1);
    const [confirmation] = claims;
    expect(confirmation.kind).toBe("confirmation");
    await settleStockAlert(container, confirmation, "sent");
    expect(await confirmStockAlert(container, confirmation.confirmationToken!)).toBe(true);
    expect(await confirmStockAlert(container, confirmation.confirmationToken!)).toBe(true);
    const [restock] = await claimStockAlerts(container, 10);
    expect(restock.kind).toBe("restock");
    expect(await prepareStockAlertDelivery(container, restock, original)).toEqual(original);
    await db("storefront_stock_alert").update({ lease_until: db.raw("now() - interval '1 minute'") });
    const [retry] = await claimStockAlerts(container, 10);
    expect(retry.idempotencyKey).toBe(restock.idempotencyKey);
    expect(await prepareStockAlertDelivery(container, retry, { ...original, subject: "Renamed" })).toEqual(original);
    await settleStockAlert(container, restock, "discard");
    expect(await db("storefront_stock_alert")).toHaveLength(1);
    await settleStockAlert(container, retry, "sent");
    expect(await db("storefront_stock_alert")).toHaveLength(0);
  });
  test("recipient budgets limit distinct requests while allowing duplicate and verified signups", async () => {
    for (let index = 0; index < 5; index++) {
      expect(await enrollStockAlert(container, { ...guest, sourceSkuId: "piece-" + index })).toBe("accepted");
    }
    expect(await enrollStockAlert(container, guest)).toBe("limited");
    expect(await enrollStockAlert(container, { ...guest, sourceSkuId: "piece-1" })).toBe("accepted");
    expect(await enrollStockAlert(container, { ...guest, verified: true })).toBe("accepted");
  });
  test("expiration and verified account takeover fence stale confirmation workers", async () => {
    await enrollStockAlert(container, guest);
    const [confirmation] = await claimStockAlerts(container, 1);
    await db("storefront_stock_alert").update({ expires_at: db.raw("now() - interval '1 second'") });
    expect(await confirmStockAlert(container, confirmation.confirmationToken!)).toBe(false);
    expect(await claimStockAlerts(container, 1)).toEqual([]);
    await enrollStockAlert(container, guest);
    const [pending] = await claimStockAlerts(container, 1);
    await enrollStockAlert(container, { ...guest, verified: true });
    expect(await prepareStockAlertDelivery(container, pending, original)).toBeNull();
    await settleStockAlert(container, pending, "retry");
    expect((await claimStockAlerts(container, 1))[0]?.kind).toBe("restock");
  });
  test("continuous withdrawal expires the request and relisting clears that deadline", async () => {
    await enrollStockAlert(container, { ...guest, verified: true });
    async function due() {
      await db("storefront_stock_alert").update({ next_attempt_at: db.fn.now() });
      return (await claimStockAlerts(container, 1))[0];
    }
    await settleStockAlert(container, await due(), "unlisted");
    const withdrawal = await db("storefront_stock_alert").first("expires_at");
    expect(withdrawal.expires_at.getTime() - Date.now()).toBeGreaterThan(29 * 86_400_000);
    await settleStockAlert(container, await due(), "unlisted");
    expect(await db("storefront_stock_alert").first("expires_at")).toEqual(withdrawal);
    await settleStockAlert(container, await due(), "defer");
    expect(await db("storefront_stock_alert").first("expires_at")).toEqual({ expires_at: null });
    await settleStockAlert(container, await due(), "unlisted");
    await db("storefront_stock_alert").update({ expires_at: db.fn.now() });
    expect(await claimStockAlerts(container, 1)).toEqual([]);
    const key = process.env.STOREFRONT_RESEND_API_KEY;
    delete process.env.STOREFRONT_RESEND_API_KEY;
    try {
      await dispatchStockAlerts(container);
    } finally {
      if (key !== undefined) process.env.STOREFRONT_RESEND_API_KEY = key;
    }
    expect(await db("storefront_stock_alert")).toHaveLength(0);
  });
  test("quota rejections preserve confirmed alerts, while a 429 after an uncertain send keeps the earlier deduplication deadline", async () => {
    const rows = () => db("storefront_stock_alert");
    const due = () => rows().update({ next_attempt_at: db.fn.now() });
    await enrollStockAlert(container, { ...guest, verified: true });
    const [initial] = await claimStockAlerts(container, 1);
    await prepareStockAlertDelivery(container, initial, original);
    await settleStockAlert(container, initial, "rate_limited", 7200);
    const limited = await rows().first();
    expect(limited.first_send_at).toBeNull();
    expect(limited.next_attempt_at.getTime()).toBeGreaterThan(Date.now() + 7100_000);
    await due();
    const [uncertain] = await claimStockAlerts(container, 1);
    expect(uncertain.idempotencyKey).toBe(initial.idempotencyKey);
    expect(await prepareStockAlertDelivery(container, uncertain, { ...original, subject: "Renamed" })).toEqual(original);
    // A timeout or crash can occur after Resend has already accepted the message.
    await settleStockAlert(container, uncertain, "retry");
    const firstSend = (await rows().first()).first_send_at;
    await due();
    const [last] = await claimStockAlerts(container, 1);
    expect(last.hadPriorSend).toBe(true);
    await prepareStockAlertDelivery(container, last, original);
    await settleStockAlert(container, last, "rate_limited");
    expect((await rows().first()).first_send_at).toEqual(firstSend);
    await rows().update({ first_send_at: db.raw("now() - interval '24 hours'") });
    expect(await claimStockAlerts(container, 1)).toEqual([]);
    expect((await rows().first()).phase).toBe("delivery_unknown");
  });
  test("an ambiguous confirmation delivery keeps its original expiry", async () => {
    await enrollStockAlert(container, guest);
    const deadline = await db("storefront_stock_alert").first("expires_at");
    const [claim] = await claimStockAlerts(container, 1);
    await prepareStockAlertDelivery(container, claim, original);
    await db("storefront_stock_alert").update({ lease_until: db.fn.now(), first_send_at: db.raw("now() - interval '23 hours'") });
    expect(await claimStockAlerts(container, 1)).toEqual([]);
    expect(await db("storefront_stock_alert").first("phase", "expires_at")).toEqual({ ...deadline, phase: "delivery_unknown" });
  });
  test("ambiguous delivery cannot replay past the provider deduplication window", async () => {
    await enrollStockAlert(container, { ...guest, verified: true });
    const [claim] = await claimStockAlerts(container, 1);
    await prepareStockAlertDelivery(container, claim, original);
    await db("storefront_stock_alert").update({ lease_until: db.fn.now(), first_send_at: db.raw("now() - interval '24 hours'") });
    expect(await claimStockAlerts(container, 1)).toEqual([]);
    expect((await db("storefront_stock_alert").first()).phase).toBe("delivery_unknown");
  });
  test("counts only confirmed requests that still stand, per product, keeping the request date through confirmation", async () => {
    const other = randomUUID();
    await enrollStockAlert(container, guest);
    await db("storefront_stock_alert").update({ requested_at: "2026-12-01T08:00:00Z" });
    const [confirmation] = await claimStockAlerts(container, 1);
    await settleStockAlert(container, confirmation, "sent");
    expect(await countWaitingStockRequests(container)).toEqual([]);
    await confirmStockAlert(container, confirmation.confirmationToken!);
    await enrollStockAlert(container, { sourceSkuId: sku, email: "account@example.test", verified: true });
    const row = (email: string, sourceSkuId: string, phase: string, expires: string | null) => ({
      id: randomUUID(), source_sku_id: sourceSkuId, email, phase, expires_at: expires && db.raw(expires),
    });
    await db("storefront_stock_alert").insert([
      row("unlisted@example.test", other, "restock", "now() + interval '30 days'"),
      row("expired@example.test", other, "restock", "now() - interval '1 second'"),
      row("pending@example.test", other, "confirmation", "now() + interval '1 day'"),
      row("unknown@example.test", other, "delivery_unknown", "now() + interval '7 days'"),
      row("legacy@example.test", "piece-legacy", "restock", null),
    ]);
    const report = await countWaitingStockRequests(container);
    expect(report).toEqual(expect.arrayContaining([
      { source_sku_id: sku, waiting: 2, oldest_at: "2026-12-01T08:00:00.000Z" },
      { source_sku_id: other, waiting: 1, oldest_at: expect.any(String) },
    ]));
    expect(report).toHaveLength(2);
    expect(JSON.stringify(report)).not.toContain("@");
  });
});
