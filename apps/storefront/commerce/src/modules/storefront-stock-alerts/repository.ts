import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys } from "@medusajs/framework/utils";
import { createHash, createHmac, randomUUID, timingSafeEqual } from "node:crypto";
import type { Knex } from "knex";

const alerts = "storefront_stock_alert";
const budgets = "storefront_stock_alert_budget";
type Phase = "confirmation" | "awaiting_confirmation" | "restock";
type Message = { subject: string; html: string; text: string };
class GuestBudgetExceeded extends Error {}
export type StockAlertClaim = {
  id: string; leaseId: string; sourceSkuId: string; email: string;
  hadPriorSend: boolean; kind: "confirmation" | "restock"; confirmationToken?: string; idempotencyKey: string;
};

function database(container: MedusaContainer): Knex {
  return container.resolve<Knex>(ContainerRegistrationKeys.PG_CONNECTION);
}

function confirmationToken(id: string): string {
  const secret = process.env.STOREFRONT_BFF_SECRET;
  if (!secret || secret.length < 32) throw new Error("Stock alert confirmation signing is unavailable.");
  const mac = createHmac("sha256", secret).update("stock-alert-confirmation:" + id).digest("base64url");
  return id + "." + mac;
}

// Keep all guest send budgets in PostgreSQL so concurrent replicas share the limits.
async function withinBudget(trx: Knex.Transaction, bucket: string, limit: number): Promise<boolean> {
  const result = await trx.raw(`INSERT INTO storefront_stock_alert_budget (bucket, started_at, used)
    VALUES (?, now(), 1) ON CONFLICT (bucket) DO UPDATE SET
      started_at = CASE WHEN storefront_stock_alert_budget.started_at <= now() - interval '1 hour'
        THEN now() ELSE storefront_stock_alert_budget.started_at END,
      used = CASE WHEN storefront_stock_alert_budget.started_at <= now() - interval '1 hour'
        THEN 1 ELSE storefront_stock_alert_budget.used + 1 END
    WHERE storefront_stock_alert_budget.used < ? OR storefront_stock_alert_budget.started_at <= now() - interval '1 hour'
    RETURNING used`, [bucket, limit]);
  return result.rows.length === 1;
}

export async function enrollStockAlert(container: MedusaContainer, input: {
  sourceSkuId: string; email: string; verified: boolean;
}): Promise<"accepted" | "limited"> {
  const email = input.email.trim().toLowerCase();
  const identity = { source_sku_id: input.sourceSkuId, email };
  return database(container).transaction(async trx => {
    await trx.raw("SELECT pg_advisory_xact_lock(hashtextextended(?, 0))", [input.sourceSkuId + ":" + email]);
    await trx(alerts).where(identity).where("expires_at", "<=", trx.fn.now()).delete();
    await trx(alerts).where({ ...identity, phase: "delivery_unknown" }).delete();
    const existing = await trx(alerts).select("id", "phase").where(identity).forUpdate().first();
    if (existing) {
      if (input.verified && existing.phase !== "restock") {
        await trx(alerts).where(identity).update(activeFields(trx));
      }
      return "accepted";
    }
    if (!input.verified) {
      const recipient = createHash("sha256").update(email).digest("hex");
      if (!await withinBudget(trx, recipient, 5) || !await withinBudget(trx, "guest-confirmations", 120)) throw new GuestBudgetExceeded();
    }
    await trx(alerts).insert({ ...identity, id: randomUUID(), phase: input.verified ? "restock" : "confirmation",
      expires_at: input.verified ? null : trx.raw("now() + interval '24 hours'") });
    return "accepted" as const;
  }).catch(error => {
    if (error instanceof GuestBudgetExceeded) return "limited" as const;
    throw error;
  });
}

function activeFields(db: Knex) {
  return { phase: "restock", expires_at: null, first_send_at: null, message: null, attempts: 0,
    next_attempt_at: db.fn.now(), lease_id: null, lease_until: null };
}

export async function confirmStockAlert(container: MedusaContainer, token: string): Promise<boolean> {
  const match = /^([a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})\.[a-zA-Z0-9_-]{43}$/.exec(token);
  if (!match || !timingSafeEqual(Buffer.from(token), Buffer.from(confirmationToken(match[1])))) return false;
  const db = database(container);
  const updated = await db(alerts).where({ id: match[1] }).whereIn("phase", ["confirmation", "awaiting_confirmation"])
    .where("expires_at", ">", db.fn.now()).update(activeFields(db));
  if (updated === 1) return true;
  // Reopening the same private link can acknowledge an active subscription
  // without resetting its lease or queuing another notification.
  return Boolean(await db(alerts).where({ id: match[1], phase: "restock" }).first("id"));
}

export async function purgeExpiredStockAlerts(container: MedusaContainer): Promise<void> {
  const db = database(container);
  await db(alerts).where("expires_at", "<=", db.fn.now()).delete();
  await db(budgets).where("started_at", "<", db.raw("now() - interval '2 hours'")).delete();
}

export async function claimStockAlerts(container: MedusaContainer, limit: number): Promise<StockAlertClaim[]> {
  const db = database(container);
  const ambiguous = await db(alerts).whereIn("phase", ["confirmation", "restock"])
    .where("first_send_at", "<=", db.raw("now() - interval '23 hours'"))
    .where(builder => builder.whereNull("lease_until").orWhere("lease_until", "<=", db.fn.now()))
    .update({ phase: "delivery_unknown", lease_id: null, lease_until: null, message: null,
      expires_at: db.raw("least(expires_at, now() + interval '7 days')") });
  if (ambiguous) {
    container.resolve(ContainerRegistrationKeys.LOGGER).warn(`Stopped retrying ${ambiguous} stock alert deliveries past the provider idempotency window.`);
  }
  const lease = randomUUID();
  const result = await db.raw(`WITH due AS (
      SELECT id FROM storefront_stock_alert WHERE phase IN ('confirmation','restock')
      AND (expires_at IS NULL OR expires_at > now())
      AND next_attempt_at <= now() AND (lease_until IS NULL OR lease_until <= now())
      ORDER BY next_attempt_at, id LIMIT ? FOR UPDATE SKIP LOCKED
    ) UPDATE storefront_stock_alert AS a SET lease_id = ?::uuid, lease_until = now() + interval '2 minutes'
    FROM due WHERE a.id = due.id RETURNING a.id, a.source_sku_id, a.email, a.phase, (a.first_send_at IS NOT NULL) AS had_prior_send`, [limit, lease]);
  return result.rows.map((row: { id: string; source_sku_id: string; email: string; had_prior_send: boolean; phase: Exclude<Phase, "awaiting_confirmation"> }) => ({
    id: row.id, leaseId: lease, sourceSkuId: row.source_sku_id, email: row.email, kind: row.phase, hadPriorSend: row.had_prior_send,
    confirmationToken: row.phase === "confirmation" ? confirmationToken(row.id) : undefined,
    idempotencyKey: `stock-alert/${row.id}/${row.phase}`,
  }));
}

export async function prepareStockAlertDelivery(container: MedusaContainer, claim: StockAlertClaim, message: Message): Promise<Message | null> {
  const db = database(container);
  // Resend retains keys for 24h. Never replay an ambiguous send beyond that window.
  const [updated] = await db(alerts).where({ id: claim.id, lease_id: claim.leaseId, phase: claim.kind })
    .where("lease_until", ">", db.fn.now())
    .where(builder => builder.whereNull("first_send_at").orWhere("first_send_at", ">", db.raw("now() - interval '23 hours'")))
    .update({ ...(claim.kind === "restock" ? { expires_at: null } : {}),
      first_send_at: db.raw("coalesce(first_send_at, now())"), message: db.raw("coalesce(message, ?::jsonb)", [JSON.stringify(message)]) })
    .returning("message");
  return updated?.message ?? null;
}

export async function settleStockAlert(container: MedusaContainer, claim: StockAlertClaim, outcome: "sent" | "discard" | "defer" | "retry" | "unlisted" | "rate_limited", retryAfterSeconds = 0): Promise<void> {
  const db = database(container);
  const row = db(alerts).where({ id: claim.id, lease_id: claim.leaseId, phase: claim.kind });
  if (outcome === "discard" || (outcome === "sent" && claim.kind === "restock")) {
    await row.delete();
  } else if (outcome === "sent") {
    await row.update({ phase: "awaiting_confirmation", message: null, lease_id: null, lease_until: null });
  } else {
    const retry = outcome === "retry" || outcome === "rate_limited";
    await row.update({ lease_id: null, lease_until: null,
      // A 429 explicitly rejected this request. A previous timeout or crashed worker may still have delivered it.
      ...(outcome === "rate_limited" && !claim.hadPriorSend ? { first_send_at: null } : {}),
      ...(claim.kind === "restock" && outcome === "unlisted" ? { expires_at: db.raw("coalesce(expires_at, now() + interval '30 days')") } : {}),
      ...(claim.kind === "restock" && outcome === "defer" ? { expires_at: null } : {}),
      attempts: retry ? db.raw("least(attempts + 1, 10)") : 0,
      next_attempt_at: retry ? db.raw("now() + greatest(least(60, power(2, attempts)) * 60, ?) * interval '1 second'", [retryAfterSeconds])
        : db.raw("now() + interval '5 minutes'") });
  }
}

export type WaitingStockRequest = { source_sku_id: string; waiting: number; oldest_at: string };

/** Confirmed requests that still stand, counted per product. Never who asked.
 * Firstout rejects the whole report for one non-UUID id or over 5000 products, so such ids and the newest
 * products past that limit are left out. */
export async function countWaitingStockRequests(container: MedusaContainer): Promise<WaitingStockRequest[]> {
  const result = await database(container).raw(`SELECT source_sku_id, count(*)::int AS waiting, min(requested_at) AS oldest_at
    FROM storefront_stock_alert WHERE phase = 'restock' AND (expires_at IS NULL OR expires_at > now())
    AND source_sku_id ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
    GROUP BY source_sku_id ORDER BY min(requested_at), source_sku_id LIMIT 5000`);
  return result.rows.map((row: { source_sku_id: string; waiting: number; oldest_at: Date }) => ({
    source_sku_id: row.source_sku_id, waiting: row.waiting, oldest_at: new Date(row.oldest_at).toISOString(),
  }));
}
