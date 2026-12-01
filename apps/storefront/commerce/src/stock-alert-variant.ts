import type { MedusaContainer } from "@medusajs/framework/types";
import { ContainerRegistrationKeys, getVariantAvailability } from "@medusajs/framework/utils";
import type { Knex } from "knex";
import { availabilityMaxAgeMs } from "./checkout-holds";
import { publicationProblems, sellRules, suitableImageUrls, type PublicationProduct, type PublicationVariant } from "./publication";
import type { StockAlertPiece } from "./stock-alert-email";

type ShopVariant = PublicationVariant & {
  title?: string;
  thumbnail?: string;
  product?: Omit<PublicationProduct, "sales_channels"> & {
    handle: string; sales_channels: { id: string; name?: string; is_disabled?: boolean }[];
    thumbnail?: string | null;
    variants?: { id: string }[];
  };
};
export type AlertVariant = StockAlertPiece & {
  sourceSkuId: string;
  orderable: boolean;
  stocked: boolean;
};

export function stockAlertPhotoUrls(variant: ShopVariant, product: NonNullable<ShopVariant["product"]>): string[] {
  const variantUrls = (variant.images ?? []).map(image => image.url);
  const productUrls = (product.images ?? []).map(image => image.url);
  const approved = suitableImageUrls(variant.metadata?.suitable_image_urls);
  if (approved?.length) {
    const attached = new Set([...variantUrls, ...productUrls]);
    return approved.filter((url): url is string => typeof url === "string" && attached.has(url));
  }
  // A product gallery can contain every finish. Only an individual SKU can inherit it.
  const candidates = [...variantUrls, variant.thumbnail];
  if (product.variants?.length === 1 && product.variants[0].id === variant.id) {
    candidates.push(...productUrls, product.thumbnail ?? undefined);
  }
  return candidates.filter((url): url is string => Boolean(url));
}

export function alertAvailability(metadata: Record<string, unknown>, available: number | null, now = Date.now()) {
  const { minimum, multiple } = sellRules(metadata);
  const needed = Math.ceil(minimum / multiple) * multiple;
  // Native availability already deducts reservations at this sales channel’s locations.
  // The projection also caps units pending a Firstout paid-order acknowledgement.
  const projected = Number(metadata.source_projected_quantity ?? metadata.source_available_quantity);
  const stock = Math.min(available ?? 0, Number.isSafeInteger(projected) ? projected : 0);
  const seen = Date.parse(String(metadata.source_observed_at));
  const fresh = Number.isFinite(seen) && seen <= now + 60_000 && now - seen <= availabilityMaxAgeMs();
  const stocked = stock >= needed && fresh;
  const offer = metadata.storefront_made_to_order_offer as Record<string, unknown> | undefined;
  const observed = Date.parse(String(offer?.observed_at));
  const madeToOrder = (available ?? 0) <= 0 && Number(offer?.remaining_capacity) >= needed &&
    observed <= now + 60_000 && now - observed <= 300_000 && Date.parse(String(offer?.expires_at)) > now;
  return { stocked, orderable: stock >= needed || madeToOrder };
}

export async function findAlertVariant(
  container: MedusaContainer, identity: { variantId: string } | { sourceSkuId: string },
): Promise<AlertVariant | null> {
  const query = container.resolve(ContainerRegistrationKeys.QUERY);
  let ids: string[];
  if ("variantId" in identity) ids = [identity.variantId];
  else {
    // A curated regroup can replace the Medusa variant ID, while the Firstout SKU ID is stable.
    const db = container.resolve(ContainerRegistrationKeys.PG_CONNECTION) as Knex;
    ids = await db("product_variant").whereNull("deleted_at")
      .whereRaw("metadata ->> 'source_sku_id' = ?", [identity.sourceSkuId]).pluck("id");
  }
  if (!ids.length) return null;
  const { data } = await query.graph({
    entity: "product_variant", filters: { id: ids },
    fields: ["id", "sku", "title", "thumbnail", "metadata", "options.value", "options.option.title",
      "prices.amount", "prices.currency_code", "images.url", "product.external_id", "product.handle", "product.title", "product.status",
      "product.options.title", "product.images.url", "product.thumbnail", "product.variants.id",
      "product.sales_channels.id", "product.sales_channels.name",
      "product.sales_channels.is_disabled"],
  });
  const publicVariants = (data as ShopVariant[]).flatMap((variant) => {
    const product = variant.product;
    const channel = product?.sales_channels?.find((item) => item.name === "DasKasas" && !item.is_disabled);
    if (!product || !channel || !/^firstout-(group-)?[a-f0-9-]{36}$/i.test(product.handle) ||
        publicationProblems(product, variant, channel.id, true).length) return [];
    return [{ variant, product, channelId: channel.id }];
  });
  if (publicVariants.length !== 1) return null;
  const { variant, product, channelId } = publicVariants[0];
  const metadata = variant.metadata!;
  const availability = await getVariantAvailability(query, { variant_ids: [variant.id], sales_channel_id: channelId });
  const name = product.title!;
  const labels = variant.options?.map(({ value }) => value).filter((v) =>
    v && v !== "Default" && v !== variant.sku && v !== name) ?? [];
  return {
    variantId: variant.id, sourceSkuId: String(metadata.source_sku_id),
    name, handle: product.handle, variantLabel: [...new Set([...labels, variant.sku])].join(" · "),
    imageUrls: stockAlertPhotoUrls(variant, product),
    ...alertAvailability(metadata, availability[variant.id]?.availability ?? 0),
  };
}
