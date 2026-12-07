import { expect, test } from "@playwright/test";
import { Client } from "pg";
import { assertLocalCheckoutEnvironment } from "./local-checkout-environment";

const skuId = process.env.STOREFRONT_TEST_CHECKOUT_SKU_ID || process.env.STOREFRONT_TEST_SKU_ID;
const backendUrl = process.env.MEDUSA_BACKEND_URL || "http://127.0.0.1:9000";
const publishableKey = process.env.NEXT_PUBLIC_MEDUSA_PUBLISHABLE_KEY;
const bffSecret = process.env.STOREFRONT_BFF_SECRET;

test.beforeEach(async ({ context }) => {
  await context.route("**/*", async (route) => {
    const host = new URL(route.request().url()).hostname;
    if (["localhost", "127.0.0.1", "::1", "[::1]"].includes(host)) await route.continue();
    else await route.abort("blockedbyclient");
  });
});

async function browserGet<T>(page: import("@playwright/test").Page, path: string) {
  // Chromium sends Secure cookies on trusted loopback origins; APIRequestContext
  // does not. Read private state through the same browser that drives checkout.
  const result = await page.evaluate(async (url) => {
    const response = await fetch(url);
    return { status: response.status, cacheControl: response.headers.get("cache-control"), body: await response.json() as unknown };
  }, path);
  return { ...result, body: result.body as T };
}

async function openHeldCheckout(page: import("@playwright/test").Page) {
  await page.goto("/product/" + skuId);
  await page.getByRole("button", { name: "Add to bag" }).click();
  await page.getByRole("dialog", { name: "Your bag" }).getByRole("button", { name: "Checkout", exact: true }).click();
  await expect(page).toHaveURL(/\/checkout$/);
  await expect(page.getByRole("heading", { name: "Checkout", level: 1 })).toBeVisible();
}

test("a guest collection checkout resolves after the browser closes and duplicate callbacks persist one order", async ({ browser, request, page }) => {
  test.setTimeout(150_000);
  test.skip(!skuId || !publishableKey || !bffSecret || !process.env.DATABASE_URL,
    "Set storefront test SKU, Medusa publishable key, BFF secret, and disposable Medusa DATABASE_URL for live checkout QA");
  assertLocalCheckoutEnvironment(process.env);
  const database = new Client({ connectionString: process.env.DATABASE_URL });
  await database.connect();
  try {
    await openHeldCheckout(page);
    await page.getByLabel("Email").fill("checkout-guest@example.com");
    await page.getByLabel("First name").fill("Checkout");
    await page.getByLabel("Last name").fill("Guest");
    await page.getByLabel("Phone").fill("+27110000000");
    await page.getByLabel("Collection", { exact: true }).check();
    await expect(page.getByRole("region", { name: "Collect in Wynberg" })).toContainText("32 4th Street, Wynberg");
    await page.getByRole("button", { name: "Review order" }).click();
    await expect(page.getByRole("heading", { name: "Review your order" })).toBeFocused();
    await expect(page.getByTestId("checkout-review-delivery")).toHaveText("Free");
    await expect(page.getByTestId("checkout-review-total")).toContainText("R");

    const preparedResponse = page.waitForResponse((response) => response.url().includes("/api/checkout/prepare"));
    await page.getByRole("button", { name: "Continue to payment" }).click();
    const prepared = await (await preparedResponse).json() as { checkout: { session_id: string; amount: number } };
    await expect(page.getByTestId("test-payment-panel")).toBeVisible();
    await expect(page.getByTestId("checkout-total")).toContainText("R");

    const bag = (await browserGet<{ id: string }>(page, "/api/bag")).body;
    const unauthorizedPayment = await request.post(backendUrl + "/store/carts/" + bag.id + "/storefront-test-payment", {
      headers: { "x-publishable-api-key": publishableKey! },
      data: { session_id: prepared.checkout.session_id, outcome: "success", event_id: "untrusted-callback-001" },
    });
    expect(unauthorizedPayment.status()).toBe(403);
    const crossOriginPayment = await page.request.post("/api/checkout/payment", {
      headers: { origin: "https://untrusted.example.com" },
      data: { session_id: prepared.checkout.session_id, outcome: "success" },
    });
    expect(crossOriginPayment.status()).toBe(403);
    const existingOrders = await database.query(
      "SELECT COUNT(*)::int AS count FROM order_cart WHERE cart_id = $1 AND deleted_at IS NULL", [bag.id],
    );
    expect(existingOrders.rows[0].count).toBe(0);
    const holdCreator = `storefront_hold:${bag.id}`;
    const expiry = new Date(Date.now() - 60_000).toISOString();
    const expiredHolds = await database.query(
      `UPDATE reservation_item
         SET metadata = jsonb_set(COALESCE(metadata, '{}'::jsonb), '{expires_at}', to_jsonb($2::text), true)
       WHERE created_by = $1 AND deleted_at IS NULL
       RETURNING id`, [holdCreator, expiry],
    );
    expect(expiredHolds.rowCount).toBeGreaterThan(0);
    await expect.poll(async () => {
      const remaining = await database.query(
        "SELECT COUNT(*)::int AS count FROM reservation_item WHERE created_by = $1 AND deleted_at IS NULL", [holdCreator],
      );
      return remaining.rows[0].count;
    }, { timeout: 75_000, intervals: [1_000, 2_000, 5_000] }).toBe(0);
    const sweptExpiry = await database.query(
      "SELECT COUNT(*)::int AS count FROM reservation_item WHERE created_by = $1 AND deleted_at IS NULL", [holdCreator],
    );
    expect(sweptExpiry.rows[0].count).toBe(0);
    const browserContext = page.context();
    const storageState = await browserContext.storageState();
    expect(storageState.cookies.find((cookie) => cookie.name === "collector_order_access")?.httpOnly).toBe(true);
    await page.getByRole("button", { name: "Simulate pending" }).click();
    await expect(page.getByTestId("payment-status")).toContainText("pending");
    await page.close();
    await browserContext.close();

    const eventId = "browser-closed-success-001";
    const callback = async (callbackEventId: string, outcome = "success") => await request.post(backendUrl + "/store/carts/" + bag.id + "/storefront-test-payment", {
      headers: {
        "x-publishable-api-key": publishableKey!,
        "x-storefront-bff-secret": bffSecret!,
      },
      data: { session_id: prepared.checkout.session_id, outcome, event_id: callbackEventId },
    });
    const first = await callback(eventId);
    expect(first.status()).toBe(200);
    expect((await first.json()).payment).toMatchObject({ status: "captured", duplicate: false });
    const replay = await callback(eventId);
    expect(replay.status()).toBe(200);
    expect((await replay.json()).payment).toMatchObject({ status: "captured", duplicate: true });
    const reusedEvent = await callback(eventId, "declined");
    expect(reusedEvent.status()).toBe(409);
    const distinctEventReplay = await callback("browser-closed-success-002");
    expect(distinctEventReplay.status()).toBe(200);
    expect((await distinctEventReplay.json()).payment).toMatchObject({ status: "captured", duplicate: true });
    const lateDecline = await callback("browser-closed-late-decline", "declined");
    expect(lateDecline.status()).toBe(200);
    expect((await lateDecline.json()).payment).toMatchObject({ status: "captured", duplicate: true });
    const committedPayment = await database.query(
      "SELECT status FROM payment_session WHERE id = $1 AND deleted_at IS NULL", [prepared.checkout.session_id],
    );
    expect(committedPayment.rows[0]?.status).toBe("captured");

    const persistedOrders = await database.query(
      "SELECT COUNT(*)::int AS count FROM order_cart WHERE cart_id = $1 AND deleted_at IS NULL", [bag.id],
    );
    const persistedReservations = await database.query(
      `SELECT COUNT(*)::int AS count
         FROM reservation_item AS reservation
         JOIN order_item AS item ON item.item_id = reservation.line_item_id
         JOIN order_cart AS cart_link ON cart_link.order_id = item.order_id
        WHERE cart_link.cart_id = $1 AND reservation.deleted_at IS NULL`, [bag.id],
    );
    const temporaryHolds = await database.query(
      "SELECT COUNT(*)::int AS count FROM reservation_item WHERE created_by = $1 AND deleted_at IS NULL", [holdCreator],
    );
    expect(persistedOrders.rows[0].count).toBe(1);
    expect(persistedReservations.rows[0].count).toBe(1);
    expect(temporaryHolds.rows[0].count).toBe(0);

    const stranger = await browser.newContext();
    try {
      const hidden = await stranger.request.get("/api/order/confirmation");
      expect(hidden.status()).toBe(404);
    } finally { await stranger.close(); }

    const restoredContext = await browser.newContext({ storageState });
    try {
      const confirmation = await restoredContext.newPage();
      await confirmation.goto("/order/confirmation");
      await expect(confirmation.getByRole("heading", { name: "Thank you. Your order is confirmed." })).toBeVisible();
      await expect(confirmation.getByText("Private order reference")).toBeVisible();
      const changedAddress = await confirmation.evaluate(async () => {
        const response = await fetch("/api/checkout/prepare", {
          method: "POST", headers: { "content-type": "application/json" },
          body: JSON.stringify({
            email: "changed@example.com", first_name: "Changed", last_name: "Address", phone: "+27110000009",
            fulfillment_type: "collection", step: "review",
          }),
        });
        return response.status;
      });
      expect(changedAddress).toBe(409);
      const privateApi = await browserGet<{
        status: string;
        order: {
          currency_code: string;
          subtotal: number;
          shipping_total: number;
          tax_total: number;
          total: number;
          email: string;
          address: { first_name: string; address_1: string; city: string; postal_code: string } | null;
        };
      }>(confirmation, "/api/order/confirmation");
      expect(privateApi.status).toBe(200);
      expect(privateApi.cacheControl).toContain("no-store");
      const persisted = privateApi.body;
      expect(persisted.status).toBe("captured");
      expect(persisted.order.currency_code).toBe("zar");
      expect(persisted.order.tax_total).toBeGreaterThan(0);
      expect(persisted.order.total).toBe(prepared.checkout.amount);
      expect(persisted.order.total).toBe(persisted.order.subtotal + persisted.order.shipping_total + persisted.order.tax_total);
      expect(persisted.order.email).toBe("checkout-guest@example.com");
      expect(persisted.order.address?.first_name).toBe("Checkout");
      expect(persisted.order.address?.address_1).toContain("32 4th Street");
      expect(persisted.order.address?.postal_code).toBe("2090");
    } finally { await restoredContext.close(); }
  } finally {
    await database.end();
  }
});

test("declined, cancelled, pending, and unknown results remain recoverable without creating an order", async ({ page }) => {
  test.skip(!skuId || !process.env.DATABASE_URL, "Set a published checkout SKU and disposable Medusa DATABASE_URL for live payment-state QA");
  assertLocalCheckoutEnvironment(process.env);
  const database = new Client({ connectionString: process.env.DATABASE_URL });
  await database.connect();
  try {
    await openHeldCheckout(page);
    await page.getByLabel("Email").fill("recovery-guest@example.com");
    await page.getByLabel("First name").fill("Recovery");
    await page.getByLabel("Last name").fill("Guest");
    await page.getByLabel("Phone").fill("+27110000003");
    await page.getByLabel("Collection", { exact: true }).check();
    await page.getByRole("button", { name: "Review order" }).click();
    await page.getByRole("button", { name: "Continue to payment" }).click();
    await expect(page.getByTestId("test-payment-panel")).toBeVisible();
    const bag = (await browserGet<{ id: string }>(page, "/api/bag")).body;

    for (const [button, status] of [
      ["Simulate decline", "declined"],
      ["Simulate cancellation", "cancelled"],
      ["Simulate pending", "pending"],
      ["Simulate unknown result", "unknown"],
    ]) {
      await page.getByRole("button", { name: button }).click();
      await expect(page.getByTestId("payment-status")).toContainText(status);
      const confirmation = await browserGet<{ status: string }>(page, "/api/order/confirmation");
      expect(confirmation.status).toBe(200);
      expect(confirmation.body.status).toBe(status);
    }
    await page.goto("/order/confirmation");
    await expect(page.getByRole("heading", { name: "Payment result is unknown" })).toBeVisible();
    const orders = await database.query(
      "SELECT COUNT(*)::int AS count FROM order_cart WHERE cart_id = $1 AND deleted_at IS NULL", [bag.id],
    );
    expect(orders.rows[0].count).toBe(0);
  } finally {
    await database.end();
  }
});

test("a configured Gauteng delivery rate is paid and saved in the order", async ({ page }) => {
  test.skip(!skuId || !process.env.STOREFRONT_TEST_DELIVERY_CITY || !process.env.STOREFRONT_TEST_DELIVERY_SUBURB ||
    !process.env.STOREFRONT_TEST_DELIVERY_POSTAL_CODE, "Set a disposable test Gauteng zone and published SKU for delivery QA");
  assertLocalCheckoutEnvironment(process.env);
  async function reviewDelivery() {
    await page.getByLabel("Email").fill("delivery-guest@example.com");
    await page.getByLabel("First name").fill("Delivery");
    await page.getByLabel("Last name").fill("Guest");
    await page.getByLabel("Phone").fill("+27110000001");
    await page.getByLabel("Street address").fill("1 Test Street");
    await page.getByLabel("Suburb").fill(process.env.STOREFRONT_TEST_DELIVERY_SUBURB!);
    await page.getByLabel("City").fill(process.env.STOREFRONT_TEST_DELIVERY_CITY!);
    await page.getByLabel("Province").fill("Gauteng");
    await page.getByLabel("Postal code").fill(process.env.STOREFRONT_TEST_DELIVERY_POSTAL_CODE!);
    const quoteResponse = page.waitForResponse((response) => response.url().includes("/api/checkout/prepare"));
    await page.getByRole("button", { name: "Review order" }).click();
    const { quote } = await (await quoteResponse).json() as { quote: { amount: number; delivery_amount: number } };
    await expect(page.getByTestId("checkout-review-total")).toContainText("R");
    return quote;
  }

  await openHeldCheckout(page);
  const bagBefore = (await browserGet<{ total: number }>(page, "/api/bag")).body;
  const firstQuote = await reviewDelivery();
  const configuredRate = Number(process.env.STOREFRONT_TEST_DELIVERY_RATE_ZAR ?? "175");
  expect(firstQuote.delivery_amount).toBe(configuredRate);
  expect(firstQuote.amount - bagBefore.total).toBe(configuredRate);

  // Backing out clears the provisional delivery and makes the bag editable again.
  await page.getByRole("button", { name: "Back to bag", exact: true }).click();
  await expect(page).toHaveURL(/\/bag$/);
  const bagAfter = (await browserGet<{ total: number; hold: { status: string } }>(page, "/api/bag")).body;
  expect(bagAfter.total).toBe(bagBefore.total);
  expect(bagAfter.hold.status).toBe("cancelled");
  await page.getByRole("main").getByRole("button", { name: "Continue to checkout" }).click();
  await expect(page).toHaveURL(/\/checkout$/);
  const quote = await reviewDelivery();
  expect(quote.amount).toBe(firstQuote.amount);

  const preparedResponse = page.waitForResponse((response) => response.url().includes("/api/checkout/prepare"));
  await page.getByRole("button", { name: "Continue to payment" }).click();
  const prepared = await (await preparedResponse).json() as { checkout: { amount: number } };
  await expect(page.getByTestId("test-payment-panel")).toBeVisible();
  const after = await page.getByTestId("checkout-total").textContent();
  expect(prepared.checkout.amount).toBe(quote.amount);
  expect(after).toContain(new Intl.NumberFormat("en-ZA", { minimumFractionDigits: 2 }).format(prepared.checkout.amount));
  await page.getByRole("button", { name: "Simulate success" }).click();
  await expect(page.getByRole("heading", { name: "Thank you. Your order is confirmed." })).toBeVisible();
  const confirmation = (await browserGet<{
    status: string;
    order: { total: number; shipping_total: number; fulfillment_type: string; address: { address_1: string; postal_code: string } };
  }>(page, "/api/order/confirmation")).body;
  expect(confirmation.status).toBe("captured");
  expect(confirmation.order.fulfillment_type).toBe("delivery");
  expect(confirmation.order.total).toBe(prepared.checkout.amount);
  expect(confirmation.order.shipping_total).toBe(configuredRate);
  expect(confirmation.order.address.address_1).toBe("1 Test Street");
  expect(confirmation.order.address.postal_code).toBe(process.env.STOREFRONT_TEST_DELIVERY_POSTAL_CODE);
});

test("native completion rejects a profiled SKU without a shipping method", async ({ page, request }) => {
  test.skip(!skuId || !publishableKey || !bffSecret || !process.env.DATABASE_URL,
    "Set a shippable checkout SKU and use the disposable local checkout stack");
  assertLocalCheckoutEnvironment(process.env);
  await page.goto("/product/" + skuId);
  await page.getByRole("button", { name: "Add to bag" }).click();
  await expect(page.getByRole("dialog", { name: "Your bag" })).toBeVisible();
  const { body: bag } = await browserGet<{ id: string }>(page, "/api/bag");
  const headers = { "x-publishable-api-key": publishableKey!, "x-storefront-bff-secret": bffSecret! };
  const cartUrl = `${backendUrl}/store/carts/${bag.id}`;
  const updated = await request.post(cartUrl, {
    headers,
    data: {
      shipping_address: {
        first_name: "Synthetic", last_name: "Shopper", address_1: "32 4th Street",
        city: "Sandton", province: "Gauteng", postal_code: "2090", country_code: "za",
      },
    },
  });
  expect(updated.ok()).toBe(true);

  const collection = await request.post(backendUrl + "/store/payment-collections", { headers, data: { cart_id: bag.id } });
  expect(collection.ok()).toBe(true);
  const { payment_collection: { id: collectionId } } = await collection.json() as { payment_collection: { id: string } };
  // The built-in system provider performs no external payment.
  const session = await request.post(`${backendUrl}/store/payment-collections/${collectionId}/payment-sessions`, {
    headers, data: { provider_id: "pp_system_default" },
  });
  expect(session.ok()).toBe(true);

  const completion = await request.post(cartUrl + "/complete", { headers, data: {} });
  const error = await completion.json() as { message?: string };
  expect(completion.status(), error.message).toBe(400);
  expect(error).toMatchObject({ message: expect.stringMatching(/no shipping method selected/i) });
  const database = new Client({ connectionString: process.env.DATABASE_URL });
  await database.connect();
  try {
    const orders = await database.query(
      "SELECT COUNT(*)::int AS count FROM order_cart WHERE cart_id = $1 AND deleted_at IS NULL", [bag.id],
    );
    expect(orders.rows[0].count).toBe(0);
  } finally {
    await database.end();
  }
});
