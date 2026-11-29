import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys } from "@medusajs/framework/utils";
import {
  claimStockAlerts, prepareStockAlertDelivery, purgeExpiredStockAlerts, settleStockAlert, type StockAlertClaim,
} from "./modules/storefront-stock-alerts/repository";
import { renderStockAlertEmail, sendStockAlertEmail, StockAlertRateLimit, stockAlertMailConfig } from "./stock-alert-email";
import { findAlertVariant } from "./stock-alert-variant";

async function deliver(
  container: MedusaContainer, claim: StockAlertClaim, config: NonNullable<ReturnType<typeof stockAlertMailConfig>>,
) {
  const piece = await findAlertVariant(container, { sourceSkuId: claim.sourceSkuId });
  if (!piece) {
    await settleStockAlert(container, claim, "unlisted");
    return;
  }
  if (claim.kind === "restock" && !piece.stocked) {
    await settleStockAlert(container, claim, "defer");
    return;
  }
  const message = renderStockAlertEmail(claim.kind, piece, config.origin, claim.confirmationToken);
  const frozen = await prepareStockAlertDelivery(container, claim, message);
  if (!frozen) return;
  await sendStockAlertEmail({ email: claim.email, message: frozen, idempotencyKey: claim.idempotencyKey }, config);
  await settleStockAlert(container, claim, "sent");
}

export async function dispatchStockAlerts(container: MedusaContainer): Promise<void> {
  await purgeExpiredStockAlerts(container);
  const config = stockAlertMailConfig();
  if (!config) return;
  const claims = await claimStockAlerts(container, 10);
  await Promise.all(claims.map(async (claim) => {
    try {
      await deliver(container, claim, config);
    } catch (error) {
      // Provider responses may contain the recipient. Log only an operational signal.
      const logger = container.resolve(ContainerRegistrationKeys.LOGGER);
      if (error instanceof StockAlertRateLimit) {
        logger.warn("DasKasas stock alert email provider returned HTTP 429. Delivery will be retried.");
        await settleStockAlert(container, claim, "rate_limited", error.retryAfterSeconds);
      } else {
        logger.warn("DasKasas stock alert delivery will be retried");
        await settleStockAlert(container, claim, "retry");
      }
    }
  }));
}
