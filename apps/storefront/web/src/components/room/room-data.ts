import { priceLabel, productPath, type StoreProduct } from "@/lib/medusa";
import { publishedDimensions } from "@/lib/product-dimensions";
import { selectedImages } from "@/lib/product-variants";

// The model depicts one finish per piece. A different finish is never substituted
// for the photographed SKU when navigating from a pin to another product.
const models = {
  delphine: { name: "Delphine", sku: "P20254PC6", finish: "grey leather", alternate: null },
  kinita: { name: "Kinita", sku: "P61349", finish: "silver", alternate: "P61350" },
  biles: { name: "Biles", sku: "P62673", finish: "grey faux leather", alternate: "P62674" },
} as const;

type Piece = keyof typeof models;
export type Entry = { id: Piece; name: string; notice?: string };
type Listing = {
  href: string;
  price: string;
  photos: string[];
  measurements: string[];
};
export type Listings = Partial<Record<Piece, Listing>>;
export type Room = { entries: Record<string, Entry>; listings: Promise<Listings> };

const pieces = Object.keys(models) as Piece[];

function listings(products: StoreProduct[]): Listings {
  const result: Listings = {};
  for (const id of pieces) {
    const sku = models[id].sku;
    const product = products.find((p) => p.variants.some((v) => v.sku === sku));
    const variant = product?.variants.find((v) => v.sku === sku);
    if (!product || !variant) continue;
    const dimensions = publishedDimensions(product, variant);
    result[id] = {
      href: productPath(product) + "?variant=" + encodeURIComponent(variant.id),
      price: priceLabel(variant),
      photos: selectedImages(product, variant).slice(0, 6),
      measurements: ["width", "depth", "height"].map((axis) => {
        const measurement = dimensions.find((m) => m.axis === axis);
        return measurement ? `${measurement.value} ${measurement.unit}` : "";
      }),
    };
  }
  return result;
}

// Share the related-products request without blocking the main product page or
// passing the full catalogue to the browser.
export function productRoom(product: StoreProduct, catalogue: Promise<StoreProduct[]>): Room | undefined {
  const entries: Record<string, Entry> = {};
  for (const variant of product.variants) {
    if (!variant.sku) continue;
    const id = pieces.find((key) => models[key].sku === variant.sku || models[key].alternate === variant.sku);
    if (!id) continue;
    const model = models[id];
    entries[variant.id] = {
      id,
      name: model.name,
      notice: variant.sku === model.sku ? undefined : `Room shows ${model.name} in ${model.finish}.`,
    };
  }
  if (Object.keys(entries).length) {
    return { entries, listings: catalogue.then((products) => listings([product, ...products])) };
  }
}
