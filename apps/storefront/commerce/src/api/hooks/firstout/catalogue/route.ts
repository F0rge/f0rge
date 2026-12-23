import type { MedusaRequest, MedusaResponse } from "@medusajs/framework/http";
import { catalogueNotification } from "../../../../firstout-catalogue-webhook";
import { syncFirstout } from "../../../../sync-firstout";

// Only suppress retries of the most recent success in this process. A
// different replica still serializes its fresh read through the sync locks.
let lastApplied: string | undefined;
let running = false;

// Firstout retains the event until it receives 204. Only the authenticated
// Ops API supplies catalogue data, even after a retry or a process restart.
export async function POST(req: MedusaRequest, res: MedusaResponse): Promise<void> {
  res.setHeader("Cache-Control", "no-store");
  const event = catalogueNotification(req.headers);
  if (typeof event === "number") {
    res.status(event).end();
    return;
  }
  if (event === lastApplied) {
    res.status(204).end();
    return;
  }
  // The in-flight read may predate this change. Leave it in Firstout's outbox.
  if (running) {
    res.status(503).end();
    return;
  }
  running = true;
  try {
    await syncFirstout(req.scope);
    lastApplied = event;
  } catch {
    res.status(503).end();
    return;
  } finally {
    running = false;
  }
  res.status(204).end();
}
