import type { MedusaRequest, MedusaResponse } from "@medusajs/framework/http";
import { z } from "@medusajs/framework/zod";
import { confirmStockAlert } from "../../../../modules/storefront-stock-alerts/repository";

const confirmation = z.object({ token: z.string().min(20).max(256).regex(/^[a-zA-Z0-9._-]+$/) }).strict();

export async function POST(req: MedusaRequest, res: MedusaResponse): Promise<void> {
  const input = confirmation.safeParse(req.body);
  try {
    if (input.success && await confirmStockAlert(req.scope, input.data.token)) {
      res.status(200).json({ status: "active" }); return;
    }
    res.status(400).json({ message: "This confirmation link is invalid or has expired." });
  } catch {
    res.status(503).json({ message: "Stock alerts are temporarily unavailable." });
  }
}
