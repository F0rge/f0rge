import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys } from "@medusajs/framework/utils";
import { countWaitingStockRequests } from "./modules/storefront-stock-alerts/repository";

let lastReport: { body: string; at: number } | null = null;

/** Tells Firstout how many shoppers wait for each product. Firstout releases separately, so failures only warn. */
export async function reportStockRequests(container: MedusaContainer, fetcher: typeof fetch = fetch): Promise<void> {
  const url = process.env.FIRSTOUT_OPS_URL;
  const token = process.env.FIRSTOUT_OPS_TOKEN;
  const companyId = process.env.FIRSTOUT_OPS_COMPANY_ID;
  if (!url || !token || !companyId) return;
  const body = JSON.stringify({ items: await countWaitingStockRequests(container) });
  // Firstout shows when the shop last reported, so an unchanged report still goes out hourly.
  if (lastReport?.body === body && Date.now() - lastReport.at < 3_600_000) return;
  let reason = "no response";
  try {
    const response = await fetcher(`${url.replace(/\/$/, "")}/stock-requests`, {
      method: "PUT",
      headers: { Authorization: `Bearer ${token}`, "X-Ops-Company-ID": companyId, "Content-Type": "application/json" },
      body,
      signal: AbortSignal.timeout(10_000),
      redirect: "error",
    });
    if (response.ok) {
      lastReport = { body, at: Date.now() };
      return;
    }
    reason = `HTTP ${response.status}`;
  } catch {
    // Timeout or network failure: the next run reports again.
  }
  container.resolve(ContainerRegistrationKeys.LOGGER).warn(`Firstout did not take the stock request counts (${reason}). Retrying next run.`);
}
