import { priceLabel, productPath, type StoreProduct } from "@/lib/medusa";
import { publishedDimensions } from "@/lib/product-dimensions";
import { selectedImages } from "@/lib/product-variants";
import { designFor, type Design } from "./designs";

function listing(products: StoreProduct[], sku: string | null) {
  if (!sku) return;
  const product = products.find((candidate) => candidate.variants.some((v) => v.sku === sku));
  const variant = product?.variants.find((candidate) => candidate.sku === sku);
  if (!product || !variant) return;
  const finish = product.variants.length > 1 ? variant.title : null;
  const photos = selectedImages(product, variant).filter((url) => url.trim()).slice(0, 6);
  return {
    sku,
    name: finish ? product.title + " · " + finish : product.title,
    price: priceLabel(variant),
    photos,
    measurements: publishedDimensions(product, variant),
    href: productPath(product) + "?variant=" + encodeURIComponent(variant.id),
  };
}

export type StudyPiece = NonNullable<ReturnType<typeof listing>>;
export type Study = {
  design: Design;
  primary: StudyPiece;
  companion?: StudyPiece;
};

// Reuse the related-products fetch. Only send the products in this page's
// rooms, with a variant-specific link. Never substitute a similar finish.
export async function productStudies(product: StoreProduct, catalogue: Promise<StoreProduct[]>) {
  const studies: Record<string, Study> = {};
  const matches = product.variants.map((variant) => ({ variant, design: designFor(variant.sku) }));
  if (!matches.some(({ design }) => design)) return studies;
  const products = [product, ...await catalogue];
  for (const { variant, design } of matches) {
    if (!design) continue;
    const primary = listing(products, design.sku);
    if (!primary) continue;
    const companion = listing(products, design.companion);
    studies[variant.id] = { design, primary, companion };
  }
  return studies;
}
