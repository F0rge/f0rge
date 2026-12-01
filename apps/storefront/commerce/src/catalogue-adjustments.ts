// Keys are the external IDs the Firstout sync assigns to these products. Titles and
// public handles can be edited in Medusa without changing the product's identity.
const adjustments = new Map<string, "withdraw" | "armchairs">([
  ["firstout-d6343a1f-80eb-491e-9443-d361905c097c", "withdraw"], // Stone Chair
  ["firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a", "withdraw"], // Thera Dining Chair
  ["firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203", "armchairs"], // Swank Chair
  ["firstout-group-f540c58b-6105-5398-958c-a2ecb436ca84", "armchairs"], // Winslet Swivel Chair
]);

export const adjustedCatalogueIds = [...adjustments.keys()];

export function isWithdrawnProduct(externalId?: string | null): boolean {
  return adjustments.get(externalId ?? "") === "withdraw";
}

export function catalogueShelf(externalId: string | null, sourceShelf?: string | null) {
  return adjustments.get(externalId ?? "") === "armchairs" ? "Armchairs" : sourceShelf;
}

type CatalogueProduct = {
  external_id: string | null;
  status: string;
  collection_id?: string | null;
  metadata?: Record<string, unknown> | null;
};

/** A partial Medusa update. A settled or unrelated product requires no write. */
export function catalogueProductUpdate(product: CatalogueProduct) {
  if (isWithdrawnProduct(product.external_id)) {
    if (product.status === "draft" && !product.collection_id) return null;
    return { status: "draft" as const, collection_id: null };
  }
  const shelf = catalogueShelf(product.external_id);
  if (shelf && product.metadata?.shop_subcategory !== shelf) return { metadata: { shop_subcategory: shelf } };
  return null;
}
