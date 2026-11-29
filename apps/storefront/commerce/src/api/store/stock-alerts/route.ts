import type { MedusaRequest, MedusaResponse } from "@medusajs/framework/http";
import { z } from "@medusajs/framework/zod";
import { enrollStockAlert } from "../../../modules/storefront-stock-alerts/repository";
import { stockAlertMailConfig } from "../../../stock-alert-email";
import { findAlertVariant } from "../../../stock-alert-variant";
import { verifiedStorefrontCustomer } from "../../../storefront-order-claims";

const enrollment = z.object({
  variant_id: z.string().max(128).regex(/^variant_[a-zA-Z0-9_-]+$/),
  email: z.string().trim().max(254).email().optional(),
}).strict();

export async function POST(req: MedusaRequest, res: MedusaResponse): Promise<void> {
  const input = enrollment.safeParse(req.body);
  if (!input.success) { res.status(400).json({ message: "Check the selected piece and email address." }); return; }
  const customer = verifiedStorefrontCustomer((req as MedusaRequest & { auth_context?: unknown }).auth_context);
  if (req.headers.authorization && !customer) {
    res.status(401).json({ message: "Sign in again to use your account email." }); return;
  }
  const email = customer?.email ?? input.data.email?.toLowerCase();
  if (!email) { res.status(400).json({ message: "Enter your email address." }); return; }
  try {
    if (!stockAlertMailConfig()) throw new Error("Mail is unavailable");
    const piece = await findAlertVariant(req.scope, { variantId: input.data.variant_id });
    if (!piece) { res.status(404).json({ message: "This piece is unavailable." }); return; }
    if (piece.orderable) { res.status(409).json({ message: "This piece is available to order." }); return; }
    // Keep the public response independent of the recipient's existing requests and send budget.
    await enrollStockAlert(req.scope, { sourceSkuId: piece.sourceSkuId, email, verified: Boolean(customer) });
    res.status(202).json({ status: customer ? "active" : "pending" });
  } catch {
    res.status(503).json({ message: "Stock alerts are temporarily unavailable." });
  }
}
