"use client";

import { Button, Stepper, cn } from "@f0rge/ui";
import Link from "next/link";
import { Fragment, useEffect, useRef, useState } from "react";
import type { MedusaVariant, StoreProduct } from "@/lib/medusa";
import type { Study } from "@/components/room/studies/products";
import type { Room } from "@/components/room/room-data";
import { ChevronDown, Truck } from "lucide-react";
import { bagRequest, useBag } from "@/components/bag";
import { useProductAttention } from "@/components/analytics/use-product-attention";
import { useStorefrontAnalytics } from "@/components/analytics/analytics-provider";
import { zarMinorUnits } from "@/lib/analytics/money";
import { formatCustomerPrice } from "@/lib/order-money";
import { offerLive } from "@/lib/made-to-order";
import { unqualifiedLegacySize } from "@/lib/product-dimensions";
import { customerFacingCopy, purchaseFeedback } from "@/lib/purchase-feedback";
import { addableRange, batchPriceParts, coversMinimum, sellRules } from "@/lib/sell-rules";
import { SHOP_CATEGORIES } from "@/lib/shop-categories";
import { ProductMedia } from "./product-media";
import styles from "./product-detail.module.css";
import { StockAlert } from "./stock-alert";
import { VariantSelector } from "./variant-selector";

function formatPrice(variant?: MedusaVariant): string {
  const amount = variant?.calculated_price?.calculated_amount;
  return amount == null ? "Price unavailable" : formatCustomerPrice(amount, variant?.calculated_price?.currency_code);
}

export function ProductDetail({ product, initialVariantId, clerkConfigured, room, studies: pendingStudies }: {
  product: StoreProduct;
  room?: Room;
  studies: Promise<Record<string, Study>>;
  initialVariantId?: string;
  clerkConfigured: boolean;
}) {
  // The related catalogue streams separately. Keep the photo, stock and buying
  // controls usable even if confirming the other pieces in a room is slow.
  const [studies, setStudies] = useState<Record<string, Study>>({});
  useEffect(() => {
    let current = true;
    pendingStudies.then((matches) => {
      if (current) setStudies(matches);
    });
    return () => { current = false; };
  }, [pendingStudies]);
  const attentionRef = useProductAttention(product.id);
  const { choice, capture } = useStorefrontAnalytics();
  const [variantId, setVariantId] = useState(initialVariantId ?? product.variants[0]?.id);
  const variant = product.variants.find((candidate) => candidate.id === variantId) ?? product.variants[0];
  const [requested, setRequested] = useState(1);
  const [adding, setAdding] = useState(false);
  const [bagMessage, setBagMessage] = useState("");
  const { bag, setBag, setOpen: openBag } = useBag();
  const feedbackRef = useRef<HTMLParagraphElement>(null);
  const quantity = variant?.inventory_quantity ?? 0;
  const offer = variant?.metadata?.made_to_order_offer;
  const offerAvailable = offerLive(offer);
  const promisedWindow = offerAvailable ? (() => {
    const start = new Date();
    const end = new Date();
    start.setUTCDate(start.getUTCDate() + offer.min_lead_time_days);
    end.setUTCDate(end.getUTCDate() + offer.max_lead_time_days);
    const date = (value: Date) => new Intl.DateTimeFormat("en-ZA", { dateStyle: "medium", timeZone: "UTC" }).format(value);
    return `${date(start)} – ${date(end)}`;
  })() : null;
  const skuCapacity = quantity > 0 ? quantity : offerAvailable ? offer.remaining_capacity : 0;
  // Sold in multiples: the bag total for this variant stays a multiple, at least the minimum.
  const rules = sellRules(variant?.metadata);
  const orderable = coversMinimum(rules, skuCapacity);
  const canRequestAlert = !!variant?.calculated_price && !orderable;
  const availability = !variant ? "This combination is unavailable"
    : skuCapacity > 0 && !orderable ? "Not available to order"
      : quantity > 0 ? "In stock" : offerAvailable ? `Made to order · ${offer.min_lead_time_days}–${offer.max_lead_time_days} days` : "Out of stock";
  const inBag = bag?.items.reduce((total, item) => total + (item.variant_id === variant?.id ? item.quantity : 0), 0) ?? 0;
  const { least: leastToAdd, most: maxQuantity } = addableRange(rules, skuCapacity, inBag);
  const chosenQuantity = Math.max(leastToAdd, Math.min(requested, maxQuantity));
  const canAdd = !!variant?.calculated_price && maxQuantity >= leastToAdd;
  const batch = variant?.calculated_price ? batchPriceParts(variant.calculated_price.calculated_amount, variant.calculated_price.currency_code, rules) : null;
  const legacySize = unqualifiedLegacySize(product, variant);
  const colour = variant?.metadata?.colour_name;
  const material = variant?.material || product.material;
  const care = variant?.metadata?.care_instructions || product.metadata?.care_instructions;
  const description = customerFacingCopy(product.description);
  const category = product.categories?.[0];
  const collection = SHOP_CATEGORIES.find(({ handle }) => product.categories?.some((item) => item.handle === handle));
  const feedback = bagMessage ? purchaseFeedback(bagMessage, true) : null;
  useEffect(() => { if (bagMessage) feedbackRef.current?.focus(); }, [bagMessage]);
  useEffect(() => {
    if (choice === "accepted") capture({
      name: "storefront_product_viewed",
      properties: { product_id: product.id, product_title: product.title },
    });
  }, [capture, choice, product.id, product.title]);

  function selectOption(optionId: string, index: number, selected: MedusaVariant) {
    if (selected.id === variant?.id) return;
    setVariantId(selected.id);
    setRequested(1);
    setBagMessage("");
    capture({
      name: "storefront_product_variant_selected",
      properties: { product_id: product.id, option_id: optionId, value_index: index, variant_id: selected.id },
    });
  }

  function selectPhoto(index: number) {
    capture({ name: "storefront_product_media_selected", properties: { product_id: product.id, media_index: index } });
  }

  async function addSelected() {
    if (!variant) return;
    setAdding(true); setBagMessage("");
    try {
      setBag(await bagRequest("POST", "/api/bag", { variant_id: variant.id, quantity: chosenQuantity }));
      setRequested(1);
      const valueMinor = zarMinorUnits((variant.calculated_price?.calculated_amount ?? NaN) * chosenQuantity);
      if (valueMinor !== null) capture({
        name: "storefront_cart_item_added",
        properties: {
          variant_id: variant.id,
          product_id: product.id,
          product_title: product.title,
          quantity: chosenQuantity,
          value_minor: valueMinor,
        },
      });
      openBag(true);
    } catch (error) {
      setBagMessage(error instanceof Error ? error.message : "Could not add this piece");
    }
    finally { setAdding(false); }
  }

  const price = formatPrice(variant);
  const addLabel = adding ? "Adding…" : "Add to bag";

  return <article aria-labelledby="product-title" className="relative mx-auto w-full max-w-7xl p-4 min-[901px]:p-6">
    <div ref={attentionRef} className="product-attention-region" aria-hidden="true" />
    <div className={styles.heading}>
      <div className="min-w-0 flex-1 space-y-1 [overflow-wrap:anywhere]">
        {category && <p className="text-sm font-medium text-primary">
          {collection
            ? <Link href={collection.href} className="underline underline-offset-4">{collection.name}</Link>
            : category.name}
        </p>}
        <h1 id="product-title" tabIndex={-1} className="text-3xl font-bold text-balance">{product.title}</h1>
        <p className="mt-1.5 text-sm text-muted-foreground">
          <span id="product-sku">{variant?.sku ? `SKU ${variant.sku}` : "Select an available combination"}</span>
          {" · "}<span role="status">{availability}</span>
        </p>
        {quantity < 1 && offerAvailable && promisedWindow && <p className="text-sm text-muted-foreground">Made to order for you. Estimated ready between {promisedWindow}.</p>}
        {/* Each part stays whole; the line may wrap only between parts. */}
          {batch && <p id="product-batch" className="text-sm text-muted-foreground">{batch.map((part, index) => <Fragment key={part}>
            <span className="whitespace-nowrap">{part}{index < batch.length - 1 && " ·"}</span>{index < batch.length - 1 && " "}
          </Fragment>)}</p>}
      </div>
      <div role="group" aria-label="Purchase controls" className={cn(styles.order, !canRequestAlert && styles.dock)}>
        <div className={styles.price}>
          <p id="product-price" aria-live="polite">{price}</p>
          {variant?.calculated_price && <p className="text-xs text-muted-foreground min-[901px]:text-[13px]">incl. VAT</p>}
        </div>
        {canAdd && <div className={styles.quantity} role="group" aria-label="Quantity">
          <Stepper label="Quantity" size="compact" value={chosenQuantity} min={leastToAdd} max={maxQuantity} step={rules.multiple} onChange={setRequested} />
        </div>}
        {!canRequestAlert && <Button size="lg" type="button" className={styles.add} disabled={!canAdd || adding} onClick={addSelected}>{addLabel}</Button>}
      </div>
    </div>

    {skuCapacity > 0 && maxQuantity < leastToAdd && <p className="mt-2 text-sm text-muted-foreground">{inBag > 0
      ? "You have the available quantity of this option in your bag."
      : `Only ${skuCapacity} available, fewer than the minimum order of ${leastToAdd}.`}</p>}
    {feedback && <p ref={feedbackRef} role={feedback.role} tabIndex={feedback.tabIndex} className="mt-3 rounded-lg border border-destructive p-4 text-sm text-destructive outline-none focus-visible:ring-2 focus-visible:ring-ring">{feedback.message}</p>}
    {product.variants.length > 1 && <div className={styles.options}><VariantSelector product={product} active={variant} onSelect={selectOption} /></div>}
    {canRequestAlert && <div className="mt-4"><StockAlert key={variant.id} variant={variant} productTitle={product.title} clerkConfigured={clerkConfigured} availability={availability} /></div>}

    <ProductMedia key={variant?.id} product={product} variant={variant} room={room} study={variant && studies[variant.id]} selectPhoto={selectPhoto}
      price={price} purchase={canAdd && <Button type="button" className="h-10 px-4" disabled={adding} onClick={addSelected}>
        {adding || chosenQuantity === 1 ? addLabel : `Add ${chosenQuantity} to bag`}
      </Button>} />

    <div className={styles.details}>
      <div>
        {(description || material || colour || legacySize || care) && <div className="space-y-3 text-muted-foreground">
          {description && <p>{description}</p>}
          {(material || colour || legacySize || care) && <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-sm">
            {colour && <><dt className="font-medium text-foreground">Colour</dt><dd>{colour}</dd></>}
            {material && <><dt className="font-medium text-foreground">Material</dt><dd>{material}</dd></>}
            {legacySize && <><dt className="font-medium text-foreground">Size (L × W × H)</dt><dd>{legacySize}</dd></>}
            {care && <><dt className="font-medium text-foreground">Care</dt><dd>{care}</dd></>}
          </dl>}
        </div>}
      </div>
      <a className="flex min-h-[51px] items-center gap-2.5 border-y text-sm font-semibold hover:bg-muted" href="#product-delivery">
        <Truck size={18} aria-hidden /> Delivery &amp; returns <ChevronDown size={17} className="ml-auto" aria-hidden />
      </a>
    </div>
  </article>;
}
