import { timingSafeEqual } from "node:crypto";
import type { IncomingHttpHeaders } from "node:http";

const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;

function configuration(env: NodeJS.ProcessEnv) {
  const secret = env.FIRSTOUT_CATALOGUE_WEBHOOK_SECRET;
  const company = env.FIRSTOUT_OPS_COMPANY_ID;
  if (!secret || !/^[!-~]{32,}$/.test(secret) || !company || !uuid.test(company) ||
      !env.FIRSTOUT_OPS_TOKEN || !env.FIRSTOUT_OPS_URL || secret === env.FIRSTOUT_OPS_TOKEN) return;
  return { company, secret };
}

export function catalogueSyncSchedule(env: NodeJS.ProcessEnv): string {
  if (env.STOREFRONT_SYNC_CRON) return env.STOREFRONT_SYNC_CRON;
  // Keep at least two reconciliation opportunities within the stock age
  // limit. Preserve the existing cadence for shorter custom windows.
  const age = Number(env.STOREFRONT_AVAILABILITY_MAX_AGE_SECONDS || 300);
  return configuration(env) && age >= 240 ? "*/2 * * * *" : "* * * * *";
}

export function catalogueNotification(headers: IncomingHttpHeaders): string | number {
  const config = configuration(process.env);
  if (!config) return 404;
  const expected = Buffer.from(`Bearer ${config.secret}`);
  const supplied = Buffer.from(headers.authorization ?? "");
  if (expected.length !== supplied.length || !timingSafeEqual(expected, supplied)) return 401;
  if (headers["x-ops-company-id"] !== config.company) return 403;
  const event = headers["x-firstout-event-id"];
  if (typeof event !== "string" || !uuid.test(event) ||
      headers["transfer-encoding"] !== undefined || (headers["content-length"] ?? "0") !== "0") return 400;
  return `${config.company}:${event}`;
}
