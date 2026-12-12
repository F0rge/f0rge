import { afterEach, describe, expect, it, vi } from "vitest";
import {
  bindStaffTab,
  setStaffTokenGetter,
  staffFetch,
  staffTabHeader,
  staffTabStatusHeader,
} from "./staff-fetch";

const jwt = (claims: object) => `header.${Buffer.from(JSON.stringify(claims)).toString("base64url")}.signature`;

describe("staff transport", () => {
  afterEach(() => {
    setStaffTokenGetter(null);
    vi.unstubAllGlobals();
  });
  it("asks for the active organisation's token on every request, including uploads", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response("{}"));
    vi.stubGlobal("fetch", fetch);
    const getToken = vi
      .fn()
      .mockResolvedValueOnce("org-a")
      .mockResolvedValueOnce("org-b");
    setStaffTokenGetter(getToken);
    await staffFetch("/api/v1/skus");
    await staffFetch("/api/v1/skus/upload", {
      method: "POST",
      body: new FormData(),
    });
    expect(fetch.mock.calls[0][1].headers.get("Authorization")).toBe(
      "Bearer org-a",
    );
    expect(fetch.mock.calls[1][1].headers.get("Authorization")).toBe(
      "Bearer org-b",
    );
    expect(fetch.mock.calls[1][1].headers.has("Content-Type")).toBe(false);
  });
  it("includes Clerk authentication for customer APIs without a separate password session", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response("{}"));
    vi.stubGlobal("fetch", fetch);
    await staffFetch("/api/v1/auth/me");
    const getToken = vi.fn().mockResolvedValue("staff");
    setStaffTokenGetter(getToken);
    await staffFetch("/api/v1/portal/orders");
    expect(getToken).toHaveBeenCalledOnce();
    expect(fetch.mock.calls[0][1].headers.has("Authorization")).toBe(false);
    expect(fetch.mock.calls[1][1].headers.get("Authorization")).toBe("Bearer staff");
  });
  it("associates protected requests with the bound tab and reacts only to tab conflicts", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>()
      .mockResolvedValueOnce(new Response(null, { status: 409 }))
      .mockResolvedValueOnce(new Response(null, {
        status: 409, headers: { [staffTabStatusHeader]: "blocked" },
      }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    const onBlocked = vi.fn();
    const unbind = bindStaffTab("firstout-tab", onBlocked);
    try {
      await staffFetch("/api/v1/skus");
      expect(onBlocked).not.toHaveBeenCalled();
      await staffFetch("/api/v1/skus");
      expect(onBlocked).toHaveBeenCalledOnce();
      expect(new Headers(fetch.mock.calls[0][1]?.headers).get(staffTabHeader)).toBe("firstout-tab");
    } finally {
      unbind();
    }
    await staffFetch("/api/v1/portal/orders");
    expect(new Headers(fetch.mock.calls[2][1]?.headers).has(staffTabHeader)).toBe(false);
  });

  it("uses Clerk's cached token and renews it once, only after a 401", async () => {
    const cached = jwt({ sid: "session-a", sub: "user", o: { id: "org-a" }, iat: 1 });
    const renewed = jwt({ sid: "session-a", sub: "user", o: { id: "org-a" }, iat: 2 });
    const getToken = vi.fn(async (options?: { skipCache?: boolean }) => options?.skipCache ? renewed : cached);
    setStaffTokenGetter(getToken);
    const statuses = [200, 401, 200, 401, 401, 403];
    const fetch = vi.fn<typeof globalThis.fetch>(async () => new Response("{}", { status: statuses.shift() }));
    vi.stubGlobal("fetch", fetch);
    const tokensSent = () => fetch.mock.calls.splice(0).map(([, init]) =>
      new Headers(init?.headers).get("Authorization")?.replace("Bearer ", ""));

    await staffFetch("/api/v1/skus");
    expect(getToken.mock.calls).toEqual([[]]);
    expect(tokensSent()).toEqual([cached]);

    const body = new FormData();
    expect((await staffFetch("/api/v1/skus/1/photo", { method: "POST", body })).status).toBe(200);
    expect(fetch.mock.calls.map(([, init]) => [init?.method, init?.body])).toEqual([["POST", body], ["POST", body]]);
    expect(tokensSent()).toEqual([cached, renewed]);

    expect((await staffFetch("/api/v1/skus")).status).toBe(401);
    expect(tokensSent()).toEqual([cached, renewed]);

    expect((await staffFetch("/api/v1/skus")).status).toBe(403);
    expect(tokensSent()).toEqual([cached]);
  });
  it.each([
    ["the session has ended", null],
    ["the organisation changed meanwhile", jwt({ sid: "session-a", sub: "user", o: { id: "org-b" } })],
    ["someone else signed in meanwhile", jwt({ sid: "session-a", sub: "other", o: { id: "org-a" } })],
  ])("does not re-send a refused request when %s", async (_case, renewed) => {
    const fetch = vi.fn(async () => new Response("{}", { status: 401 }));
    vi.stubGlobal("fetch", fetch);
    setStaffTokenGetter(async (options) => options?.skipCache ? renewed : jwt({ sid: "session-a", sub: "user", o: { id: "org-a" } }));
    expect((await staffFetch("/api/v1/customers", { method: "POST", body: "{}" })).status).toBe(401);
    expect(fetch).toHaveBeenCalledOnce();
  });
  it.each([
    [jwt({ sub: "u", sid: "a", orgId: "one" }), jwt({ sub: "u", sid: "a", orgId: "two" })],
    [jwt({ sub: "u", sid: "a", org_id: "one" }), jwt({ sub: "u", sid: "b", org_id: "one" })],
    [jwt({ sub: "u" }), jwt({ sub: "u" })],
    ["invalid", "invalid"],
  ])("returns the original 401 if session continuity cannot be established", async (cached, fresh) => {
    const denied = new Response(null, { status: 401 });
    const fetch = vi.fn().mockResolvedValue(denied);
    vi.stubGlobal("fetch", fetch);
    setStaffTokenGetter(async (options) => options?.skipCache ? fresh : cached);
    expect(await staffFetch("/api/v1/customers", { method: "POST", body: "{}" })).toBe(denied);
    expect(fetch).toHaveBeenCalledOnce();
  });
  it("fails closed on token retrieval error rather than silently falling back", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    setStaffTokenGetter(async () => {
      throw new Error("expired");
    });
    await expect(staffFetch("/api/v1/skus")).rejects.toThrow("expired");
    expect(fetch).not.toHaveBeenCalled();
  });
});
