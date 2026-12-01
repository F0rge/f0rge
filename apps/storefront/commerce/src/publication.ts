import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys, MedusaError, ProductStatus } from "@medusajs/framework/utils";
import { isIP } from "node:net";
import { catalogueAdjustment } from "./catalogue-adjustments";

export const CURATED_PRODUCT_METADATA_KEY = "firstout_curated_catalogue";

export type PublicationVariant = {
  id: string;
  sku?: string | null;
  metadata?: Record<string, unknown> | null;
  material?: string | null;
  length?: number | null;
  width?: number | null;
  height?: number | null;
  options?: { value?: string; option?: { title?: string } }[];
  prices?: { amount?: number; currency_code?: string }[];
  images?: { url?: string }[];
};
export type PublicationProduct = {
  id: string;
  external_id?: string | null;
  handle?: string | null;
  title?: string | null;
  description?: string | null;
  status?: string;
  metadata?: Record<string, unknown> | null;
  material?: string | null;
  length?: number | null;
  width?: number | null;
  height?: number | null;
  options?: { title?: string }[];
  images?: { url?: string }[];
  sales_channels?: { id: string }[];
};

function usefulText(value: unknown, min: number): boolean {
  return typeof value === "string" && value.trim().length >= min;
}
function positive(value: unknown): boolean {
  return (typeof value === "number" || (typeof value === "string" && value.trim() !== "")) &&
    Number.isFinite(Number(value)) && Number(value) > 0;
}

export function hasTaxInclusiveZarPrice(variant: Pick<PublicationVariant, "prices" | "metadata">): boolean {
  return variant.metadata?.source_price_includes_tax === true &&
    !!variant.prices?.some((price) => price.currency_code === "zar" && positive(price.amount));
}
function hasFiniteMadeToOrderOffer(value: unknown): boolean {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const offer = value as Record<string, unknown>;
  return typeof offer.id === "string" && Number.isSafeInteger(offer.remaining_capacity) &&
    Number(offer.remaining_capacity) > 0 && Number.isSafeInteger(offer.min_lead_time_days) &&
    Number(offer.min_lead_time_days) > 0 && Number.isSafeInteger(offer.max_lead_time_days) &&
    Number(offer.max_lead_time_days) >= Number(offer.min_lead_time_days) &&
    typeof offer.expires_at === "string" && Number.isFinite(Date.parse(offer.expires_at)) &&
    Date.parse(offer.expires_at) > Date.now();
}
export function suitableImageUrls(value: unknown): unknown[] | null {
  if (Array.isArray(value)) return value;
  if (typeof value !== "string") return null;
  try {
    const parsed: unknown = JSON.parse(value);
    return Array.isArray(parsed) ? parsed : null;
  } catch { return null; }
}
function publicImage(url: unknown): url is string {
  if (typeof url !== "string") return false;
  try {
    const parsed = new URL(url);
    const host = parsed.hostname.toLowerCase().replace(/^\[|\]$/g, "");
    const localDemoImage = process.env.NODE_ENV !== "production" &&
      process.env.STOREFRONT_ALLOW_LOCAL_TEST_IMAGES === "true" &&
      parsed.protocol === "http:" && host === "127.0.0.1" && parsed.port === "3004" &&
      parsed.pathname.startsWith("/demo/") && !parsed.username && !parsed.password && !parsed.search;
    if (localDemoImage) return true;
    const privateName = host === "localhost" || !host.includes(".") ||
      [".localhost", ".local", ".internal", ".lan", ".test", ".invalid"].some((suffix) => host.endsWith(suffix));
    return parsed.protocol === "https:" && !parsed.username && !parsed.password &&
      !parsed.search && !privateName && !isIP(host);
  } catch { return false; }
}

function variantHasAvailability(variant: PublicationVariant): boolean {
  return positive(variant.metadata?.source_available_quantity) ||
    hasFiniteMadeToOrderOffer(variant.metadata?.storefront_made_to_order_offer);
}

export function publicationProblems(
  product: PublicationProduct, variant: PublicationVariant, channelId?: string | null, allowSoldOut = false,
): string[] {
  const problems: string[] = [];
  if (product.status !== ProductStatus.PUBLISHED) problems.push("product is not published");
  if (channelId && !product.sales_channels?.some((channel) => channel.id === channelId)) problems.push("product is not in the cart sales channel");
  if (!usefulText(product.title, 3) || !usefulText(variant.sku, 1) ||
      !usefulText(variant.metadata?.source_sku_id, 1)) problems.push("product or SKU identity is incomplete");
  const optionKeys = new Set((product.options || []).map((option) => option.title).filter(Boolean));
  const selected = new Map((variant.options || []).map((option) => [option.option?.title, option.value]));
  if (!optionKeys.size || selected.size !== optionKeys.size ||
      [...optionKeys].some((key) => !usefulText(selected.get(key), 1))) problems.push("variant options are incomplete");
  if (!hasTaxInclusiveZarPrice(variant)) problems.push("tax-inclusive ZAR price is missing");
  const gallery = new Set([...(product.images || []), ...(variant.images || [])].map((image) => image.url).filter(publicImage));
  const attested = suitableImageUrls(variant.metadata?.suitable_image_urls);
  if (attested?.length && !attested.every((url) => publicImage(url) && gallery.has(url))) {
    problems.push("attested gallery photos must be public images on this variant");
  }
  if (!allowSoldOut && !variantHasAvailability(variant)) {
    problems.push("stock or a positive lead time is required");
  }
  return problems;
}

const publicationFields = [
  "id", "sku", "metadata", "material", "length", "width", "height", "options.value", "options.option.title",
  "prices.amount", "prices.currency_code", "images.url",
  "product.id", "product.external_id", "product.handle", "product.title", "product.description", "product.status",
  "product.metadata", "product.material", "product.length", "product.width", "product.height",
  "product.options.title", "product.images.url", "product.sales_channels.id",
];

type BasketLine = { variant_id?: string | null; quantity: unknown };

export function basketVariantTotals(lines: BasketLine[], affected: Set<string>): Map<string, number> {
  const totals = new Map<string, number>();
  for (const { variant_id, quantity } of lines) {
    if (!variant_id || !affected.has(variant_id)) continue;
    const value = Number(quantity);
    const total = (totals.get(variant_id) ?? 0) + value;
    if (!Number.isSafeInteger(value) || value < 0 || !Number.isSafeInteger(total)) {
      throw new MedusaError(MedusaError.Types.INVALID_DATA, "Choose a valid quantity for this piece.");
    }
    totals.set(variant_id, total);
  }
  return totals;
}

// Native Medusa also checks reservations and locks cart writes. This cap keeps
// its backorder escape hatch limited to Firstout's finite made-to-order offers.
function basketQuantityLimit(variant: PublicationVariant): number {
  const stocked = Number(variant.metadata?.source_projected_quantity ?? variant.metadata?.source_available_quantity);
  if (Number.isSafeInteger(stocked) && stocked > 0) return stocked;
  if (positive(variant.metadata?.source_available_quantity)) return 0;
  const offer = variant.metadata?.storefront_made_to_order_offer;
  return hasFiniteMadeToOrderOffer(offer) ? Number((offer as Record<string, unknown>).remaining_capacity) : 0;
}

function ruleValue(value: unknown): number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0 ? value : 1;
}

/** Firstout's selling rules from variant metadata; absent, null or malformed means 1. */
export function sellRules(metadata: Record<string, unknown> | null | undefined): { multiple: number; minimum: number } {
  return { multiple: ruleValue(metadata?.sell_multiple), minimum: ruleValue(metadata?.min_quantity) };
}

// Matches the storefront's "sold in pairs" wording.
function soldIn(multiple: number): string {
  return multiple === 2 ? "This piece is sold in pairs" : `This piece is sold in sets of ${multiple}`;
}

// Messages avoid "stock", "inventory" and "remaining capacity": the web BFF rewrites those.
export function sellRuleProblem(total: number, metadata: Record<string, unknown> | null | undefined): string | null {
  const { multiple, minimum } = sellRules(metadata);
  if (total % multiple) return `${soldIn(multiple)}.`;
  if (total < minimum) return `The minimum order for this piece is ${minimum}.`;
  return null;
}

export async function assertVariantsPurchasable(
  container: MedusaContainer, variantIds: string[], channelId?: string | null, totals?: Map<string, number>,
): Promise<void> {
  if (!variantIds.length) return;
  const query = container.resolve(ContainerRegistrationKeys.QUERY);
  const { data } = await query.graph({
    entity: "product_variant", fields: publicationFields, filters: { id: variantIds },
  });
  const variants = data as (PublicationVariant & { product?: PublicationProduct })[];
  const found = new Map(variants.map((variant) => [variant.id, variant]));
  for (const id of variantIds) {
    const variant = found.get(id);
    if (!variant?.product) throw new MedusaError(MedusaError.Types.NOT_ALLOWED, `Variant ${id} is unavailable`);
    if (catalogueAdjustment(variant.product) === "withdraw") {
      throw new MedusaError(MedusaError.Types.NOT_ALLOWED, "This piece is no longer available in the shop.");
    }
    if (!variant.product.external_id?.startsWith("firstout-")) {
      if (variant.product.status !== ProductStatus.PUBLISHED ||
          (channelId && !variant.product.sales_channels?.some(({ id }) => id === channelId))) {
        throw new MedusaError(MedusaError.Types.NOT_ALLOWED, "This piece is no longer available in the shop.");
      }
      continue;
    }
    const problems = publicationProblems(variant.product, variant, channelId);
    if (problems.length) throw new MedusaError(MedusaError.Types.NOT_ALLOWED, `Variant ${id} is unavailable: ${problems.join("; ")}`);
    // Only the add and update hooks pass totals. Completion runs after payment and must not refuse.
    if (!totals) continue;
    const total = totals.get(id) ?? 0;
    const cap = basketQuantityLimit(variant);
    const { multiple, minimum } = sellRules(variant.metadata);
    const least = Math.ceil(minimum / multiple) * multiple;
    if (cap > 0 && cap - (cap % multiple) < least) {
      const rule = minimum > multiple ? `The minimum order for this piece is ${minimum}` : soldIn(multiple);
      throw new MedusaError(MedusaError.Types.NOT_ALLOWED, `${rule}, and fewer than ${least} are available right now.`);
    }
    const problem = sellRuleProblem(total, variant.metadata);
    if (problem) throw new MedusaError(MedusaError.Types.INVALID_DATA, problem);
    // A valid total above the cap is also above the cap rounded down to the multiple.
    if (total > cap) {
      throw new MedusaError(MedusaError.Types.NOT_ALLOWED, "That quantity is no longer available for this piece.");
    }
  }
}

export async function assertPublishedProductComplete(container: MedusaContainer, productId: string): Promise<void> {
  const query = container.resolve(ContainerRegistrationKeys.QUERY);
  const { data } = await query.graph({
    entity: "product", filters: { id: productId },
    fields: [
      "id", "external_id", "handle", "title", "description", "status", "metadata", "material", "length", "width", "height",
      "options.title", "images.url", "sales_channels.id",
      "variants.id", "variants.sku", "variants.metadata", "variants.material", "variants.length",
      "variants.width", "variants.height", "variants.options.value", "variants.options.option.title",
      "variants.prices.amount", "variants.prices.currency_code", "variants.images.url",
    ],
  });
  const product = data[0] as PublicationProduct & { variants?: PublicationVariant[] } | undefined;
  if (!product || !product.external_id?.startsWith("firstout-") || product.status !== ProductStatus.PUBLISHED) return;
  if (catalogueAdjustment(product) === "withdraw") {
    throw new MedusaError(MedusaError.Types.NOT_ALLOWED, "This piece is withdrawn from the shop.");
  }
  if (!product.variants?.length) throw new MedusaError(MedusaError.Types.NOT_ALLOWED, "Published product has no variants");
  const allowSoldOut = product.metadata?.[CURATED_PRODUCT_METADATA_KEY] === true &&
    (product.variants.some(variantHasAvailability) || product.variants.every((variant) => {
      const tokens = variant.metadata?.firstout_gallery_photo_tokens;
      const urls = suitableImageUrls(variant.metadata?.suitable_image_urls);
      return Array.isArray(tokens) && tokens.length === 6 && tokens.every(token => typeof token === "string" && token.length > 0) &&
        new Set(tokens).size === 6 && urls?.length === 6 && new Set(urls).size === 6 &&
        urls.every(url => variant.images?.some(image => image.url === url));
    }));
  for (const variant of product.variants) {
    const problems = publicationProblems(product, variant, null, allowSoldOut);
    if (problems.length) throw new MedusaError(MedusaError.Types.NOT_ALLOWED, `Variant ${variant.id} cannot be published: ${problems.join("; ")}`);
  }
}
