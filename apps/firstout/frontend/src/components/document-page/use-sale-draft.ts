"use client";

import { useEffect, useMemo, useState } from "react";

import { mergeCartBySku, type CartEditorProps, type CartLine } from "@/components/cart-editor";
import { can, type CustomerOption, type PriceListOption, type SalePricePreview, type SkuOption } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { mayBePriced } from "@/lib/sale-preview";
import type { QuantityRuleRefusal } from "@/lib/sale-quantity-rule";

type SaleDraftOptions<L> = {
  reference: { skus: SkuOption[]; customers: CustomerOption[]; priceLists: PriceListOption[] };
  initial: () => { customerId: string; cart: CartLine[]; salesStaffId: string; notePrinted: string; noteInternal: string };
  /** The document's lines for this cart. Keep it stable: a new function prices again. */
  toLines: (cart: CartLine[]) => L[];
  /** The server's prices for those lines. Keep it stable too. */
  previewPrices: (payload: { customer_id: string; lines: L[] }, signal: AbortSignal) => Promise<SalePricePreview>;
  pricingFailure: string;
  /** After any edit someone makes to the document (not to the product finder). */
  onEdit?: () => void;
  readOnly?: boolean;
};

const noop = () => {};

/** The state of a quote or tax invoice being written: what `CartEditor` edits, priced by the server. */
export function useSaleDraft<L>({
  reference, initial, toLines, previewPrices, pricingFailure, onEdit = noop, readOnly = false,
}: SaleDraftOptions<L>) {
  const { skus, customers, priceLists } = reference;
  const { user } = useAuth();
  const [start] = useState(initial);
  const [customerId, setCustomerId] = useState(start.customerId);
  const [cart, setCart] = useState(start.cart);
  const [salesStaffId, setSalesStaffId] = useState(start.salesStaffId);
  const [notePrinted, setNotePrinted] = useState(start.notePrinted);
  const [noteInternal, setNoteInternal] = useState(start.noteInternal);
  const [skuId, setSkuId] = useState("");
  const [qty, setQty] = useState<number | "">(1);
  const [refusal, setRefusal] = useState<QuantityRuleRefusal | null>(null);
  const [pricing, setPricing] = useState<{ key: string; preview?: SalePricePreview; error?: string } | null>(null);
  const [pricingAttempt, setPricingAttempt] = useState(0);

  const selectedCustomer = customers.find((row) => row.id === customerId) ?? null;
  const products = useMemo(
    () => skus.filter((sku) => !sku.is_archived && sku.is_sellable && mayBePriced(sku, selectedCustomer, priceLists)),
    [priceLists, selectedCustomer, skus],
  );
  const lines = useMemo(() => toLines(cart), [cart, toLines]);
  const pricingKey = JSON.stringify({ customerId, lines, pricingAttempt });
  const priced = pricing?.key === pricingKey ? pricing : null;

  useEffect(() => {
    if (!customerId || !lines.length) return;
    const controller = new AbortController();
    previewPrices({ customer_id: customerId, lines }, controller.signal)
      .then((preview) => {
        if (!controller.signal.aborted) setPricing({ key: pricingKey, preview });
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setPricing({ key: pricingKey, error: err instanceof Error ? err.message : pricingFailure });
        }
      });
    return () => controller.abort();
  }, [customerId, lines, pricingKey, previewPrices, pricingFailure]);

  const edit = <T,>(setter: (value: T) => void) => (value: T) => {
    setter(value);
    onEdit();
  };
  const editCart = edit<(current: CartLine[]) => CartLine[]>(setCart);
  const editor = {
    canBreakBatches: can(user, "sales.price_override"),
    canDiscount: can(user, "till.discount"),
    quantityRefusal: refusal,
    products,
    cart,
    onAdd: (sku, quantity) => {
      if (readOnly) return false;
      editCart((current) => mergeCartBySku(current, sku, quantity));
      return true;
    },
    onUpdateLine: (key, patch) =>
      editCart((current) => current.map((line) => (line.key === key ? { ...line, ...patch } : line))),
    onRemoveLine: (key) => editCart((current) => current.filter((line) => line.key !== key)),
    skuId,
    onSkuIdChange: setSkuId,
    qty,
    onQtyChange: setQty,
    customers,
    customerId,
    onCustomerChange: edit(setCustomerId),
    selectedCustomer,
    preview: priced?.preview,
    pricingError: priced?.error,
    onRetryPricing: () => setPricingAttempt((attempt) => attempt + 1),
    salesStaffId,
    onSalesStaffChange: edit(setSalesStaffId),
    notePrinted,
    onNotePrintedChange: edit(setNotePrinted),
    noteInternal,
    onNoteInternalChange: edit(setNoteInternal),
  } satisfies Partial<CartEditorProps>;

  return { editor, lines, setCart, setRefusal };
}
