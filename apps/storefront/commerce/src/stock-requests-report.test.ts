import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys } from "@medusajs/framework/utils";

const counts = jest.fn();
jest.mock("./modules/storefront-stock-alerts/repository", () => ({ countWaitingStockRequests: () => counts() }));

const sku = "4a75a5dd-bbd7-4520-9d87-75ef30a319c8";
const waiting = [{ source_sku_id: sku, waiting: 3, oldest_at: "2026-12-01T08:00:00.000Z" }];
const env = { FIRSTOUT_OPS_URL: "https://firstout.test/ops/", FIRSTOUT_OPS_TOKEN: "token", FIRSTOUT_OPS_COMPANY_ID: "company" };

function setup(status = 200) {
  let report!: typeof import("./stock-requests-report").reportStockRequests;
  jest.isolateModules(() => { report = require("./stock-requests-report").reportStockRequests; });
  const logger = { warn: jest.fn() };
  const container = { resolve: (key: string) => key === ContainerRegistrationKeys.LOGGER ? logger : undefined } as unknown as MedusaContainer;
  const fetcher = jest.fn(async () => new Response("{}", { status })) as unknown as jest.MockedFunction<typeof fetch>;
  return { run: () => report(container, fetcher), fetcher, logger };
}

const saved = { ...process.env };
beforeEach(() => { counts.mockReset(); Object.assign(process.env, env); counts.mockResolvedValue(waiting); });
afterEach(() => { process.env = { ...saved }; jest.useRealTimers(); });

test("replaces Firstout's counts with every product's waiting shoppers and no personal data", async () => {
  const { run, fetcher } = setup();
  await run();
  const [url, init] = fetcher.mock.calls[0];
  expect(url).toBe("https://firstout.test/ops/stock-requests");
  expect(init).toMatchObject({ method: "PUT", headers: { Authorization: "Bearer token", "X-Ops-Company-ID": "company" } });
  expect(JSON.parse(String(init?.body))).toEqual({ items: waiting });
  expect(String(init?.body)).not.toMatch(/@|email|"id"/);
});

test("sends an empty list so the last shopper leaving clears the count", async () => {
  counts.mockResolvedValue([]);
  const { run, fetcher } = setup();
  await run();
  expect(JSON.parse(String(fetcher.mock.calls[0][1]?.body))).toEqual({ items: [] });
});

test("skips an unchanged report for up to an hour after Firstout accepted it", async () => {
  jest.useFakeTimers({ now: new Date("2026-12-17T10:00:00Z"), doNotFake: ["queueMicrotask", "nextTick"] });
  const { run, fetcher } = setup();
  await run();
  await run();
  expect(fetcher).toHaveBeenCalledTimes(1);
  jest.setSystemTime(new Date("2026-12-17T11:00:00Z"));
  await run();
  expect(fetcher).toHaveBeenCalledTimes(2);
});

test("does nothing when ops commerce is not configured", async () => {
  delete process.env.FIRSTOUT_OPS_TOKEN;
  const { run, fetcher } = setup();
  await run();
  expect(fetcher).not.toHaveBeenCalled();
  expect(counts).not.toHaveBeenCalled();
});

test.each([404, 401, 500])("Firstout answering %i logs one quiet warning and retries next run", async (status) => {
  const { run, fetcher, logger } = setup(status);
  await expect(run()).resolves.toBeUndefined();
  expect(logger.warn).toHaveBeenCalledTimes(1);
  expect(logger.warn.mock.calls[0][0]).toContain(`HTTP ${status}`);
  expect(logger.warn.mock.calls[0][0]).not.toContain(sku);
  await run();
  expect(fetcher).toHaveBeenCalledTimes(2);
});

test("a timeout warns without the payload", async () => {
  const { run, fetcher, logger } = setup();
  fetcher.mockRejectedValue(new DOMException("The operation timed out.", "TimeoutError"));
  await expect(run()).resolves.toBeUndefined();
  expect(logger.warn).toHaveBeenCalledWith("Firstout did not take the stock request counts (no response). Retrying next run.");
});
