// Shop shelves are product metadata, not Medusa categories. Sofas & Armchairs is one
// category (handle sofas-armchairs) with shelves named Sofas and Armchairs.
// These titles and handles are the live catalogue rows. The same file is copied to
// apps/storefront/web/src/lib/catalogue-adjustments.ts; a test keeps the copies equal.

export const ARMCHAIRS_SUBCATEGORY = "Armchairs";
export const SHOP_SUBCATEGORY_KEY = "shop_subcategory";

type Adjustment = "withdraw" | "armchairs";

type CatalogueRule = {
  action: Adjustment;
  titles: readonly string[];
  ids: readonly string[];
};

const RULES: readonly CatalogueRule[] = [
  {
    action: "withdraw",
    titles: ["Stone Chair"],
    ids: ["firstout-d6343a1f-80eb-491e-9443-d361905c097c"],
  },
  {
    action: "withdraw",
    titles: ["Thera Dining Chair"],
    ids: ["firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a"],
  },
  {
    action: "armchairs",
    titles: ["Swank Chair"],
    ids: ["firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203"],
  },
  {
    action: "armchairs",
    titles: ["Winslet Swivel Chair"],
    ids: ["firstout-group-f540c58b-6105-5398-958c-a2ecb436ca84"],
  },
];

export type CatalogueProductRef = {
  title?: string | null;
  handle?: string | null;
  external_id?: string | null;
};

function identity(value: string | null | undefined): string {
  return value?.trim().toLowerCase() ?? "";
}

/** Withdraw wins when a row matches both kinds of rule. */
export function catalogueAdjustment(product: CatalogueProductRef): Adjustment | null {
  const title = product.title?.trim() ?? "";
  const ids = new Set([identity(product.handle), identity(product.external_id)].filter(Boolean));
  const matches = RULES.filter((rule) => rule.titles.includes(title) || rule.ids.some((id) => ids.has(id)));
  if (matches.some((rule) => rule.action === "withdraw")) return "withdraw";
  if (matches.some((rule) => rule.action === "armchairs")) return "armchairs";
  return null;
}

export type ShopCatalogueRow = CatalogueProductRef & {
  id: string;
  status?: string | null;
  collection_id?: string | null;
  metadata?: Record<string, unknown> | null;
};

export type ShopCatalogueChange = {
  id: string;
  title: string;
  handle: string | null;
  action: Adjustment;
  already: boolean;
  detail: string;
};

function subcategoryName(metadata: Record<string, unknown> | null | undefined): string | null {
  const value = metadata?.[SHOP_SUBCATEGORY_KEY];
  if (typeof value !== "string") return null;
  const name = value.trim();
  return name || null;
}

/** What a dry-run or apply would do. Rows that already match the target are included and marked already. */
export function planShopCatalogueAdjustments(rows: ShopCatalogueRow[]): ShopCatalogueChange[] {
  const changes: ShopCatalogueChange[] = [];
  for (const row of rows) {
    const action = catalogueAdjustment(row);
    if (!action) continue;
    const title = row.title?.trim() || row.handle || row.external_id || row.id;
    const handle = row.handle ?? row.external_id ?? null;
    if (action === "withdraw") {
      const already = row.status === "draft" && !row.collection_id;
      const from = row.status || "unknown";
      const collection = row.collection_id ? `, collection ${row.collection_id}` : "";
      changes.push({
        id: row.id, title, handle, action,
        already,
        detail: already ? "already a draft with no collection" : `status ${from}${collection} → draft, no collection`,
      });
      continue;
    }
    const from = subcategoryName(row.metadata);
    const already = from === ARMCHAIRS_SUBCATEGORY;
    changes.push({
      id: row.id, title, handle, action,
      already,
      detail: already ? "already on the Armchairs shelf" : `shelf ${from ?? "none"} → ${ARMCHAIRS_SUBCATEGORY}`,
    });
  }
  return changes;
}
