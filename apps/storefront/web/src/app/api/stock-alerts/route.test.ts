import { NextRequest } from "next/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CustomerAuthError, getCustomerContext, customerMedusaFetch } from "@/lib/customer-auth";
import { POST as subscribe } from "./route";
import { POST as confirm } from "./confirm/route";

vi.mock("server-only", () => ({}));
vi.mock("@/lib/customer-auth", async (importOriginal) => ({
  ...await importOriginal<typeof import("@/lib/customer-auth")>(),
  customerMedusaFetch: vi.fn(),
  getCustomerContext: vi.fn(),
}));

const account = { id: "cus_fixture", token: "verified-fixture-token", email: "account@example.test", first_name: "", last_name: "" };
const variant = "variant_gold";
function request(body: unknown, headers: Record<string, string> = {}) {
  return new NextRequest("https://shop.example.test/api/stock-alerts", {
    method: "POST", headers: { "content-type": "application/json", host: "shop.example.test", ...headers }, body: JSON.stringify(body),
  });
}

describe("stock alert BFF", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(getCustomerContext).mockResolvedValue(null);
  });
  it("uses the server account and drops a substituted address or identity", async () => {
    vi.mocked(getCustomerContext).mockResolvedValue(account);
    vi.mocked(customerMedusaFetch).mockResolvedValue({ status: 202, payload: { status: "active" } });
    const response = await subscribe(request({ variant_id: variant, email: "different@example.test", verified: true }));
    expect(response.status).toBe(202);
    expect(await response.json()).toEqual({ status: "active" });
    expect(customerMedusaFetch).toHaveBeenCalledWith(account, "/store/stock-alerts", "POST", { variant_id: variant });
  });
  it("requires guest verification even if the browser claims an account", async () => {
    vi.mocked(customerMedusaFetch).mockResolvedValue({ status: 202, payload: { status: "pending", secret: "hidden" } });
    const response = await subscribe(request({ variant_id: variant, email: " guest@example.test ", account_id: account.id }, { authorization: "Bearer untrusted" }));
    expect(await response.json()).toEqual({ status: "pending" });
    expect(customerMedusaFetch).toHaveBeenCalledWith(null, "/store/stock-alerts", "POST", { variant_id: variant, email: "guest@example.test" });
  });
  it("rejects cross-origin, non-JSON and invalid submissions before commerce", async () => {
    expect((await subscribe(request({}, { origin: "https://other.example.test" }))).status).toBe(403);
    expect((await subscribe(request({}, { "content-type": "text/plain" }))).status).toBe(415);
    expect((await subscribe(request({ variant_id: "../x", email: "guest@example.test" }))).status).toBe(400);
    expect((await subscribe(request({ variant_id: variant, email: "wrong" }))).status).toBe(400);
    expect((await subscribe(request({ variant_id: variant }))).status).toBe(401);
    expect(customerMedusaFetch).not.toHaveBeenCalled();
  });
  it("keeps account failures distinct from guest sessions", async () => {
    vi.mocked(getCustomerContext).mockRejectedValue(new CustomerAuthError(401));
    expect((await subscribe(request({ variant_id: variant, email: "guest@example.test" }))).status).toBe(401);
    expect(customerMedusaFetch).not.toHaveBeenCalled();
  });
  it("bounds request bytes before loading the account or commerce", async () => {
    const oversize = { token: "é".repeat(2200) };
    expect((await confirm(request(oversize))).status).toBe(413);
    expect((await subscribe(request({}, { "content-length": "5000" }))).status).toBe(413);
    expect(getCustomerContext).not.toHaveBeenCalled();
    expect(customerMedusaFetch).not.toHaveBeenCalled();
  });
  it.each([400, 401, 404, 409, 429, 503])("handles commerce %i without disclosing internals", async status => {
    vi.mocked(customerMedusaFetch).mockResolvedValue({ status, payload: { message: "internal response detail" } });
    const response = await subscribe(request({ email: "guest@example.test", variant_id: variant }));
    expect(response.status).toBe(status);
    expect(await response.text()).not.toContain("internal response detail");
    expect(response.headers.get("cache-control")).toContain("no-store");
  });
  it("confirms only the supplied token without a signed-in account", async () => {
    vi.mocked(customerMedusaFetch).mockResolvedValue({ status: 200, payload: { status: "active" } });
    expect((await confirm(request({ token: "" }))).status).toBe(400);
    const response = await confirm(request({ token: "fixture.confirmation.token", email: "ignored@example.test" }));
    expect(await response.json()).toEqual({ status: "active" });
    expect(customerMedusaFetch).toHaveBeenCalledWith(null, "/store/stock-alerts/confirm", "POST", { token: "fixture.confirmation.token" });
    expect(getCustomerContext).not.toHaveBeenCalled();
  });
});
