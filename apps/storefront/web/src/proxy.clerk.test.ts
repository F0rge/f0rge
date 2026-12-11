import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { NextRequest } from "next/server";

// The real clerkMiddleware with a fake development-instance key: no network is
// needed for the handshake decision, so this guards the seam the mock cannot.
describe("proxy with the real Clerk middleware (development instance)", () => {
  const env = {
    STOREFRONT_PRIVATE_PREVIEW: "off",
    STOREFRONT_INDEXING_ENABLED: "true",
    RAILWAY_ENVIRONMENT_NAME: "production",
    NEXT_PUBLIC_BASE_URL: "https://storefront.example",
    NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY: `pk_test_${Buffer.from("example-app-00.clerk.accounts.dev$").toString("base64")}`,
    CLERK_SECRET_KEY: "sk_test_fake_secret_for_tests",
    STOREFRONT_CLERK_JWT_TEMPLATE: "storefront_medusa",
    CLERK_TELEMETRY_DISABLED: "1",
  };
  const html = { accept: "text/html,application/xhtml+xml", "user-agent": "Googlebot/2.1" };

  beforeEach(() => {
    for (const [name, value] of Object.entries(env)) vi.stubEnv(name, value);
    vi.resetModules();
  });
  afterEach(() => vi.unstubAllEnvs());

  it("serves a cookieless crawler a 200 for / on the first response", async () => {
    const { proxy } = await import("./proxy");
    const response = await proxy(new NextRequest("https://storefront.example/", { headers: html }), {} as never);
    expect(response.status).toBe(200);
    expect(response.headers.get("location")).toBeNull();
    expect(response.headers.get("x-robots-tag")).toBeNull();
  });

  it.each([
    ["/account", html],
    ["/", { ...html, cookie: "__client_uat=0" }],
  ] as const)("still sends %s to the Clerk handshake", async (path, headers) => {
    const { proxy } = await import("./proxy");
    const response = await proxy(new NextRequest(`https://storefront.example${path}`, { headers }), {} as never);
    expect(response.status).toBe(307);
    expect(response.headers.get("location")).toMatch(/^https:\/\/example-app-00\.clerk\.accounts\.dev\/v1\/client\/handshake\?/);
  });
});
