import { randomUUID } from "node:crypto";
import path from "node:path";
import { medusaIntegrationTestRunner } from "@medusajs/test-utils";
import { createApiKeysWorkflow, createProductsWorkflow, linkSalesChannelsToApiKeyWorkflow, linkSalesChannelsToStockLocationWorkflow } from "@medusajs/medusa/core-flows";
import type { IProductModuleService, ISalesChannelModuleService, IStockLocationService } from "@medusajs/framework/types";
import { ContainerRegistrationKeys, generateJwtToken, Modules, ProductStatus } from "@medusajs/framework/utils";
import type { Knex } from "knex";
import { dispatchStockAlerts } from "./stock-alerts";
import { writeStock } from "./sync-firstout";

const enabled = process.env.STOREFRONT_NATIVE_STOCK_ALERT_TEST === "1";
if (enabled) {
  const loopback = ["localhost", "127.0.0.1", "[::1]"];
  if (!process.env.DATABASE_URL || !process.env.REDIS_URL || !loopback.includes(process.env.DB_HOST ?? "") ||
      !loopback.includes(new URL(process.env.DATABASE_URL).hostname) || !loopback.includes(new URL(process.env.REDIS_URL).hostname)) {
    throw new Error("Native stock alert tests require disposable loopback services");
  }
  jest.setTimeout(180000);
  const cwd = path.resolve(__dirname, "..");
  const secret = "synthetic-stock-alert-test-bff-secret";
  medusaIntegrationTestRunner({
    moduleName: "stockalert-" + randomUUID().slice(0, 8), cwd, medusaConfigFile: cwd,
    env: { STOREFRONT_BFF_SECRET: secret, STOREFRONT_STOCK_ALERT_PUBLIC_URL: "https://shop.example.test",
      STOREFRONT_CLERK_ISSUER: "https://identity.example.test", STOREFRONT_RESEND_API_KEY: "fake", STOREFRONT_RESEND_FROM: "shop@example.test" },
    testSuite: ({ getContainer, api }) => {
      it("enrolls through HTTP, confirms only by POST and emits one restock after the minimum is available", async () => {
        const container = getContainer();
        const messages: { subject: string; html: string; text: string; to: string[] }[] = [];
        let refuseOneSend = false;
        const outbound = jest.spyOn(global, "fetch").mockImplementation(async (url, init) => {
          if (url !== "https://api.resend.com/emails") throw new Error("Unexpected outbound request");
          if (refuseOneSend) {
            refuseOneSend = false;
            return Response.json({ name: "daily_quota_exceeded" }, { status: 429, headers: { "Retry-After": "60" } });
          }
          messages.push(JSON.parse(String(init?.body)));
          return Response.json({ id: randomUUID() });
        });
        try {
          const channels = container.resolve<ISalesChannelModuleService>(Modules.SALES_CHANNEL);
          const channel = await channels.createSalesChannels({ name: "DasKasas" });
          const location = await container.resolve<IStockLocationService>(Modules.STOCK_LOCATION).createStockLocations({ name: "Alert stock" });
          await linkSalesChannelsToStockLocationWorkflow(container).run({ input: { id: location.id, add: [channel.id] } });
          const { result: [key] } = await createApiKeysWorkflow(container).run({ input: { api_keys: [{ title: "Alert fixture", type: "publishable", created_by: "" }] } });
          await linkSalesChannelsToApiKeyWorkflow(container).run({ input: { id: key.id, add: [channel.id] } });
          const sourceSkuId = randomUUID();
          const handle = "firstout-" + sourceSkuId;
          const hero = "https://medusa.firstout.co.za/static/synthetic-chair.jpg";
          const { result: [product] } = await createProductsWorkflow(container).run({ input: { products: [{
            title: "Synthetic chair", external_id: handle, handle, status: ProductStatus.PUBLISHED, images: [{ url: hero }],
            sales_channels: [{ id: channel.id }], options: [{ title: "Finish", values: ["Oak"] }],
            variants: [{ title: "Oak", sku: "CHAIR", manage_inventory: true, options: { Finish: "Oak" }, prices: [{ amount: 500, currency_code: "zar" }],
              metadata: { source_sku_id: sourceSkuId, source_price_includes_tax: true, source_available_quantity: 2, source_projected_quantity: 2,
                source_observed_at: new Date().toISOString(), sell_multiple: 2 } }],
          }] } });
          const variantId = product.variants![0].id;
          await writeStock(container, variantId, location.id, 1);
          const session = { headers: { "x-storefront-bff-secret": secret, "x-publishable-api-key": key.token }, validateStatus: () => true };
          const contact = { email: "guest@example.test", variant_id: variantId };
          expect((await api.post("/store/stock-alerts", contact, { ...session, headers: { "x-publishable-api-key": key.token } })).status).toBe(403);
          const invalidAccount = { ...session, headers: { ...session.headers, authorization: "Bearer invalid" } };
          expect((await api.post("/store/stock-alerts", contact, invalidAccount)).status).toBe(401);
          expect((await api.post("/store/stock-alerts", contact, session)).data).toEqual({ status: "pending" });
          expect((await api.post("/store/stock-alerts", contact, session)).status).toBe(202);
          const db = container.resolve<Knex>(ContainerRegistrationKeys.PG_CONNECTION);
          await db("storefront_stock_alert_budget").where({ bucket: "guest-confirmations" }).update({ used: 120 });
          const suppressed = await api.post("/store/stock-alerts", { ...contact, email: "limited@example.test" }, session);
          const existing = await api.post("/store/stock-alerts", contact, session);
          expect([suppressed.status, suppressed.data]).toEqual([existing.status, existing.data]);
          expect(await db("storefront_stock_alert").where({ email: "limited@example.test" })).toHaveLength(0);
          await dispatchStockAlerts(container);
          expect(messages).toHaveLength(1);
          expect(messages[0].subject).toBe("Confirm your Synthetic chair stock alert");
          expect(messages[0].html).toContain(`src="${hero}" alt="Synthetic chair · Oak · CHAIR"`);
          const token = messages[0].text.match(/#token=([A-Za-z0-9._-]+)/)?.[1];
          expect(token).toBeTruthy();
          expect((await api.post("/store/stock-alerts/confirm", { token }, session)).status).toBe(200);
          expect((await api.post("/store/stock-alerts/confirm", { token }, session)).status).toBe(200);
          const accountEmail = "account@example.test";
          const tokenForAccount = generateJwtToken({
            actor_type: "customer", actor_id: "cus_fixture", auth_identity_id: "auth_fixture", auth_provider: "storefront-clerk",
            user_metadata: { email: accountEmail, email_verified: true, clerk_subject: "user_fixture", clerk_issuer: "https://identity.example.test" },
          }, { secret: process.env.JWT_SECRET, expiresIn: "5m" });
          const signedIn = { ...session, headers: { ...session.headers, authorization: `Bearer ${tokenForAccount}` } };
          expect((await api.post("/store/stock-alerts", { ...contact, email: "unrelated@example.test" }, signedIn)).data).toEqual({ status: "active" });
          await dispatchStockAlerts(container);
          expect(messages).toHaveLength(1);
          await writeStock(container, variantId, location.id, 2);
          const makeDue = () => db("storefront_stock_alert").where({ source_sku_id: sourceSkuId }).update({ next_attempt_at: db.fn.now() });
          const products = container.resolve<IProductModuleService>(Modules.PRODUCT);
          await products.updateProducts(product.id, { status: ProductStatus.DRAFT });
          await makeDue();
          expect((await api.post("/store/stock-alerts", contact, session)).status).toBe(404);
          await dispatchStockAlerts(container);
          expect(messages).toHaveLength(1);
          await products.updateProducts(product.id, { status: ProductStatus.PUBLISHED });
          await makeDue();
          expect((await api.post("/store/stock-alerts", contact, session)).status).toBe(409);
          refuseOneSend = true;
          await dispatchStockAlerts(container);
          expect(messages).toHaveLength(2);
          const waiting = await db("storefront_stock_alert").where({ source_sku_id: sourceSkuId });
          expect(waiting).toHaveLength(1);
          expect(waiting[0].first_send_at).toBeNull();
          await makeDue();
          await dispatchStockAlerts(container);
          await dispatchStockAlerts(container);
          expect(messages).toHaveLength(3);
          expect(messages.slice(1).flatMap((message) => message.to).sort()).toEqual([accountEmail, contact.email].sort());
          expect(messages[1].text).toContain("/product/" + sourceSkuId + "?variant=" + variantId);
          expect(messages[1].html).toContain(`src="${hero}" alt="Synthetic chair · Oak · CHAIR"`);
        } finally { outbound.mockRestore(); }
      });
    },
  });
} else {
  test.skip("native stock alert HTTP journey requires disposable PostgreSQL and Redis", () => undefined);
}
