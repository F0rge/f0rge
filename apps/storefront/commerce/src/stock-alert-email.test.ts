import { renderStockAlertEmail, sendStockAlertEmail, stockAlertMailConfig } from "./stock-alert-email";
import { alertAvailability } from "./stock-alert-variant";

const origin = "https://shop.example.test";
const variant = { name: "Table & Chair", variantLabel: 'Oak <Natural> · SKU01', variantId: "variant_123",
  handle: "firstout-group-11111111-1111-1111-1111-111111111111", imageUrl: "https://medusa.firstout.co.za/static/hero.jpg" };

test("mail uses the stock-alert origin override and falls back to the configured storefront", () => {
  const base = { STOREFRONT_RESEND_API_KEY: "synthetic", STOREFRONT_RESEND_FROM: "test@example.test", STOREFRONT_PUBLIC_URL: origin };
  expect(stockAlertMailConfig(base)?.origin).toBe(origin);
  expect(stockAlertMailConfig({ ...base, STOREFRONT_STOCK_ALERT_PUBLIC_URL: "https://www.daskasas.co.za" })?.origin).toBe("https://www.daskasas.co.za");
  expect(() => stockAlertMailConfig({ ...base, STOREFRONT_STOCK_ALERT_PUBLIC_URL: origin + "/other" })).toThrow();
  expect(stockAlertMailConfig({})).toBeNull();
});

test("approved confirmation renders with escaped labels, host-restricted images and a fragment-only capability", () => {
  const mail = renderStockAlertEmail("confirmation", { ...variant, imageUrl: "https://external.example.test/phish.jpg" }, origin, "secret.token");
  expect(mail.html).toContain("Table &amp; Chair");
  expect(mail.html).toContain("Oak &lt;Natural&gt;");
  expect(mail.html).not.toContain("external.example.test");
  expect(mail.text).toContain("Oak <Natural>");
  expect(mail.text).toContain(origin + "/stock-alerts/confirm#token=secret.token");
});

test("restock links directly to the variant and sends one multipart email with the persisted key", async () => {
  const mail = renderStockAlertEmail("restock", variant, origin);
  expect(mail.html).toContain(variant.imageUrl);
  expect(mail.text).toContain(origin + "/product/" + variant.handle + "?variant=" + variant.variantId);
  const request = jest.fn().mockResolvedValue(Response.json({ id: "email_fixture" }));
  const input = { email: "buyer@example.test", message: mail, idempotencyKey: "stock-alert/test/restock" };
  await expect(sendStockAlertEmail(input, { apiKey: "fake", from: "shop@example.test" }, request)).resolves.toBe("email_fixture");
  const [url, options] = request.mock.calls[0];
  expect(url).toBe("https://api.resend.com/emails");
  expect(options.headers["Idempotency-Key"]).toBe(input.idempotencyKey);
  expect(JSON.parse(options.body)).toEqual({ from: "shop@example.test", to: [input.email], ...mail });
  request.mockResolvedValue(Response.json({ message: input.email }, { status: 429 }));
  await expect(sendStockAlertEmail(input, { apiKey: "fake", from: "shop@example.test" }, request)).rejects.toThrow("HTTP 429");
});

test("a restock needs enough native stock after holds, pending sales, and an up-to-date observation", () => {
  const now = Date.now(), metadata = { sell_multiple: 2, min_quantity: 3, source_projected_quantity: 4, source_observed_at: new Date(now).toISOString() };
  expect(alertAvailability(metadata, 4, now)).toEqual({ stocked: true, orderable: true });
  expect(alertAvailability(metadata, 3, now)).toEqual({ stocked: false, orderable: false });
  expect(alertAvailability({ ...metadata, source_projected_quantity: 0 }, 4, now).stocked).toBe(false);
  expect(alertAvailability(metadata, 4, now + 36000000).stocked).toBe(false);
  const offer = { remaining_capacity: 4, expires_at: new Date(now + 100000).toISOString(), observed_at: metadata.source_observed_at };
  expect(alertAvailability({ ...metadata, storefront_made_to_order_offer: offer }, 0, now)).toEqual({ stocked: false, orderable: true });
});
