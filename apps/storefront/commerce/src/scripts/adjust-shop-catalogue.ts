import type { ExecArgs } from "@medusajs/framework/types";
import { ContainerRegistrationKeys, MedusaError, ProductStatus } from "@medusajs/framework/utils";
import { updateProductsWorkflow } from "@medusajs/medusa/core-flows";
import { ARMCHAIRS_SUBCATEGORY, planShopCatalogueAdjustments, SHOP_SUBCATEGORY_KEY, type ShopCatalogueRow } from "../catalogue-adjustments";

// Dry-run unless the operator opts in. A non-local database also needs the host named
// in SHOP_CATALOGUE_CONFIRM_HOST, so a checkout of this script cannot write production by accident.
//
// From apps/storefront/commerce, against the database in that service's DATABASE_URL:
//   npx medusa exec ./src/scripts/adjust-shop-catalogue.ts
//   SHOP_CATALOGUE_APPLY=1 npx medusa exec ./src/scripts/adjust-shop-catalogue.ts
// On a hosted database, add SHOP_CATALOGUE_CONFIRM_HOST=<hostname from the dry-run line>.
//
// Stone Chair and Thera Dining Chair become drafts (recoverable; not deleted).
// Swank Chair and Winslet Swivel Chair stay published and move to the Armchairs shelf.
// The Firstout sync applies the same rules, so a later sync does not put them back.

const pageSize = 100;
const localHosts = new Set(["localhost", "127.0.0.1", "::1"]);

function databaseHost(): string {
  const raw = process.env.DATABASE_URL;
  if (!raw) return "(DATABASE_URL unset)";
  try {
    return new URL(raw).hostname || "(unknown host)";
  } catch {
    return "(unparseable DATABASE_URL)";
  }
}

function applyRequested(): boolean {
  return process.env.SHOP_CATALOGUE_APPLY === "1" || process.argv.includes("--apply");
}

export default async function adjustShopCatalogue({ container }: ExecArgs) {
  const logger = container.resolve(ContainerRegistrationKeys.LOGGER);
  const query = container.resolve(ContainerRegistrationKeys.QUERY);
  const host = databaseHost();
  const apply = applyRequested();
  const confirmed = localHosts.has(host) || process.env.SHOP_CATALOGUE_CONFIRM_HOST === host;
  logger.info(`Shop catalogue adjustment (${apply ? "apply" : "dry-run"}). Database host: ${host}`);
  if (apply && !confirmed) {
    logger.error(`Refusing to write ${host}. Re-run the dry-run, then set SHOP_CATALOGUE_CONFIRM_HOST=${host} together with SHOP_CATALOGUE_APPLY=1.`);
    throw new MedusaError(MedusaError.Types.NOT_ALLOWED, `Shop catalogue adjustment was not applied to ${host}`);
  }

  const rows: ShopCatalogueRow[] = [];
  for (let skip = 0; ; skip += pageSize) {
    const { data } = await query.graph({
      entity: "product",
      fields: ["id", "title", "handle", "external_id", "status", "collection_id", "metadata"],
      pagination: { skip, take: pageSize },
    });
    rows.push(...data as ShopCatalogueRow[]);
    if (data.length < pageSize) break;
  }

  const changes = planShopCatalogueAdjustments(rows);
  if (!changes.length) {
    logger.info("No Stone Chair, Thera Dining Chair, Swank Chair, or Winslet Swivel Chair rows matched.");
    return;
  }
  for (const change of changes) {
    const where = change.handle ? `${change.title} (${change.handle})` : change.title;
    logger.info(`${apply && !change.already ? "apply" : "dry-run"}: ${where} — ${change.detail}`);
  }
  const pending = changes.filter((change) => !change.already);
  if (!apply || !pending.length) {
    logger.info(apply ? "Nothing left to change." : `Dry-run only. ${pending.length} change(s) waiting. Set SHOP_CATALOGUE_APPLY=1 to write them.`);
    return;
  }

  for (const change of pending) {
    const update = change.action === "withdraw"
      ? { status: ProductStatus.DRAFT, collection_id: null }
      : { metadata: { [SHOP_SUBCATEGORY_KEY]: ARMCHAIRS_SUBCATEGORY } };
    await updateProductsWorkflow(container).run({ input: { selector: { id: change.id }, update } });
  }
  logger.info(`Applied ${pending.length} shop catalogue change(s).`);
}
