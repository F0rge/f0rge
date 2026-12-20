import { join } from "node:path";
import { JobLoader } from "@medusajs/framework/jobs";
import { createMedusaContainer } from "@medusajs/framework/utils";
import { asValue } from "@medusajs/framework/awilix";
import { catalogueSyncSchedule } from "./firstout-catalogue-webhook";

test("switches to two-minute reconciliation only with a dedicated webhook and a safe freshness window", () => {
  const ops = {
    FIRSTOUT_OPS_URL: "https://firstout.test/api/v1/ops-commerce/v1",
    FIRSTOUT_OPS_COMPANY_ID: "5b2f8c3e-4a1d-4c55-9a7e-0d1c2b3a4f5e",
    FIRSTOUT_OPS_TOKEN: "synthetic-ops-secret-of-32-characters",
  };
  const enabled = { ...ops, FIRSTOUT_CATALOGUE_WEBHOOK_SECRET: "different-notification-secret-of-32-characters" };
  for (const secret of [undefined, "short", " ".repeat(32), ops.FIRSTOUT_OPS_TOKEN]) {
    expect(catalogueSyncSchedule({ ...ops, FIRSTOUT_CATALOGUE_WEBHOOK_SECRET: secret })).toBe("* * * * *");
  }
  expect(catalogueSyncSchedule(enabled)).toBe("*/2 * * * *");
  expect(catalogueSyncSchedule({ ...enabled, STOREFRONT_AVAILABILITY_MAX_AGE_SECONDS: "120" })).toBe("* * * * *");
  expect(catalogueSyncSchedule({ ...enabled, STOREFRONT_SYNC_CRON: "*/3 * * * *" })).toBe("*/3 * * * *");
});

class DiscoveredJobs extends JobLoader {
  readonly names: string[] = [];

  protected register(job: Parameters<JobLoader["register"]>[0]): void {
    this.names.push(job.config.name);
  }
}

test("discovered jobs retain commerce processing without the retired Firstout exception relay", async () => {
  const container = createMedusaContainer();
  container.register("logger", asValue({ debug: jest.fn(), info: jest.fn() }));
  const jobs = new DiscoveredJobs(join(__dirname, "jobs"), container);

  await jobs.load();

  expect(jobs.names).not.toContain("sync-storefront-live-exceptions");
  expect(jobs.names).toEqual(expect.arrayContaining([
    "sync-firstout-products",
    "expire-storefront-checkout-holds",
    "retry-storefront-order-handoffs",
    "process-storefront-paystack-webhooks",
    "sync-storefront-fulfillment-events",
    "retry-storefront-notifications",
    "dispatch-stock-alerts",
    "report-stock-requests",
  ]));
});
