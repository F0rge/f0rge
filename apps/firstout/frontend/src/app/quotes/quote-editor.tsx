"use client";

import { formatDate } from "@/lib/dates";
import { Button, Modal, Stack, Tag, TextInput } from "@carbon/react";
import { Checkmark, Close, Copy, Download, Purchase, Send, TrashCan, View } from "@carbon/icons-react";
import { useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";

import { ActionModal, StockLocationFields, type StockChoice } from "@/app/orders/order-dialogs";
import { CartEditor, type CartLine } from "@/components/cart-editor";
import { useDocumentAction } from "@/components/document-page/document-page";
import { DocumentNotice, DocumentUnavailable, SummaryRow } from "@/components/document-page/document-parts";
import { useSaleDraft } from "@/components/document-page/use-sale-draft";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import {
  acceptQuote,
  cancelQuote,
  canMutateQuotes,
  canUseTill,
  createQuote,
  deleteQuote,
  downloadQuotePdf,
  duplicateQuote,
  formatZarAmount,
  getQuote,
  getSku,
  markQuoteSent,
  previewQuotePdf,
  previewQuotePrices,
  replaceQuote,
  type CreateQuotePayload,
  type CustomerOption,
  type PriceListOption,
  type Quote,
  type SalesStaffOption,
  type SkuOption,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { quantityRuleRefusal } from "@/lib/sale-quantity-rule";
import { referenceQueries, useSaleReference } from "@/lib/queries";
import { anyLineBlocked } from "@/lib/sale-preview";
import {
  acceptedQuoteOrderLink,
  defaultValidUntil,
  isQuoteOpen,
  quoteActions,
  quoteState,
  quoteStateInfo,
} from "@/lib/quote-state";
import { rememberedColleague } from "@/lib/sales-staff";

const WALK_IN_CUSTOMER_NAME = "Walk-in customer";

type Loaded = {
  skus: SkuOption[];
  customers: CustomerOption[];
  priceLists: PriceListOption[];
  quote: Quote | null;
};

/** New quote (no id) or an existing one: the till's cart in quote mode. */
export function QuoteEditor({ id }: { id?: string }) {
  const router = useRouter();
  const { user } = useAuth();
  const canMutate = canMutateQuotes(user);
  const client = useQueryClient();
  // A saved new quote becomes an edit of that quote before the route changes.
  const [quoteId, setQuoteId] = useState(id);
  const quoteQuery = useQuery({
    queryKey: ["quotes", quoteId],
    queryFn: () => getQuote(quoteId!),
    enabled: Boolean(quoteId),
    // The form seeds once from this quote; never seed it from a copy cached by an earlier visit.
    gcTime: 0,
  });
  const quote = quoteQuery.data ?? null;
  const closed = Boolean(quote && !isQuoteOpen(quote));
  const needsFinder = Boolean(user && (!quoteId || (quote && !closed)));
  const reference = useSaleReference(needsFinder);
  const staff = useQuery({ ...referenceQueries.salesStaffOptions, enabled: needsFinder });
  const loaded: Loaded | null = closed ? { quote, skus: [], customers: [], priceLists: [] }
    : needsFinder && reference.data ? { ...reference.data, quote } : null;
  const failure = quoteQuery.error ?? (needsFinder ? reference.error : null);
  const loadError = failure && !loaded ? failure.message || "Could not load the quote." : null;
  const colleagues = staff.data ?? null;
  const colleaguesError = staff.isError;

  if (loadError) {
    return (
      <DocumentUnavailable
        heading={id ? "Quote" : "New quote"}
        notice={<DocumentNotice kind="error" title="Could not load the quote" subtitle={loadError} />}
        back={{ href: "/quotes", label: "Back to quotes" }}
      />
    );
  }
  if (!loaded) return <PageLoading label="Loading quote…" />;
  return (
    <QuoteForm
      // A saved new quote becomes an edit of that quote.
      key={loaded.quote?.id ?? "new"}
      loaded={loaded}
      colleagues={colleagues}
      colleaguesError={colleaguesError}
      canMutate={canMutate}
      canSell={canUseTill(user)}
      onSaved={(quote) => {
        client.setQueryData(["quotes", quote.id], quote);
        setQuoteId(quote.id);
        if (!id) router.replace(`/quotes/${quote.id}`);
      }}
    />
  );
}

const quoteLines = (cart: CartLine[]) =>
  cart.map((line) => ({ sku_id: line.sku.id, qty: line.qty, discount_percent: line.discountPercent }));

function QuoteForm({
  loaded, colleagues, colleaguesError, canMutate, canSell, onSaved,
}: {
  loaded: Loaded;
  colleagues: SalesStaffOption[] | null;
  colleaguesError: boolean;
  canMutate: boolean;
  canSell: boolean;
  onSaved: (quote: Quote) => void;
}) {
  const router = useRouter();
  const { user } = useAuth();
  const { skus, customers, quote } = loaded;
  const editable = canMutate && (!quote || isQuoteOpen(quote));
  const [dirty, setDirty] = useState(false);
  // Prices again when the saved quote changes: it keeps its own VAT rate and prices.
  const previewPrices = useCallback(
    (payload: Parameters<typeof previewQuotePrices>[0], signal: AbortSignal) =>
      previewQuotePrices({ ...payload, ...(quote ? { quote_id: quote.id } : {}) }, signal),
    [quote],
  );
  const { editor, lines, setCart, setRefusal } = useSaleDraft({
    reference: loaded,
    initial: () => ({
      customerId: quote?.customer_id ?? customers.find((row) => row.name === WALK_IN_CUSTOMER_NAME)?.id ?? "",
      cart: (quote?.lines ?? []).flatMap((line) => {
        const sku = skus.find((item) => item.id === line.sku_id);
        return sku ? [{ key: line.id, sku, qty: line.qty, discountPercent: Number(line.discount_percent) }] : [];
      }),
      salesStaffId: quote ? quote.sales_staff_id ?? "" : rememberedColleague(),
      notePrinted: quote?.notes ?? "",
      noteInternal: quote?.internal_note ?? "",
    }),
    toLines: quoteLines,
    previewPrices,
    pricingFailure: "Could not check the quote prices.",
    onEdit: () => setDirty(true),
    readOnly: !editable,
  });
  const [validUntil, setValidUntil] = useState(quote ? quote.valid_until ?? "" : defaultValidUntil());
  const [error, setError] = useState<string | null>(null);
  const { busy: saving, run } = useDocumentAction(setError);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [acceptOpen, setAcceptOpen] = useState(false);
  const [cancelOpen, setCancelOpen] = useState(false);
  const [stock, setStock] = useState<StockChoice>({ holdStock: true, locationId: "" });
  const missingLines = (quote?.lines ?? []).filter((line) => !skus.some((sku) => sku.id === line.sku_id));

  // Lines on an archived SKU are not in the catalogue list; fetch them once.
  useEffect(() => {
    if (!missingLines.length || !quote || !isQuoteOpen(quote)) return;
    let live = true;
    Promise.all(missingLines.map((line) => getSku(line.sku_id))).then((found) => {
      if (!live) return;
      setCart((current) => [
        ...current,
        ...missingLines.flatMap((line, index) => current.some((row) => row.key === line.id) ? [] : [{
          key: line.id, sku: found[index], qty: line.qty, discountPercent: Number(line.discount_percent),
        }]),
      ]);
    }).catch(() => { if (live) setError("A product on this quote could not be loaded."); });
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per loaded quote
  }, [quote?.id]);

  const colleagueChosen = !colleagues?.length || colleagues.some((item) => item.id === editor.salesStaffId);
  const valid = editable && !!editor.customerId && lines.length > 0 && colleagueChosen && !!validUntil &&
    !anyLineBlocked(editor.preview);

  function payload(): CreateQuotePayload {
    return {
      customer_id: editor.customerId,
      lines: lines.map((line) => ({ ...line, discount_percent: String(line.discount_percent) })),
      notes: editor.notePrinted.trim() || null,
      internal_note: editor.noteInternal.trim() || null,
      valid_until: validUntil || null,
      sales_staff_id: editor.salesStaffId || null,
    };
  }

  async function save(): Promise<Quote | null> {
    if (!valid || saving) return null;
    let saved: Quote | null = null;
    await run("Could not save the quote.", async () => {
      saved = quote ? await replaceQuote(quote.id, payload()) : await createQuote(payload());
      setDirty(false);
      onSaved(saved);
    }, { onError: (err) => setRefusal(quantityRuleRefusal(err)) });
    return saved;
  }

  /** Saved changes first, so the PDF and the till see what is on screen. */
  async function withSaved(action: (saved: Quote) => Promise<void> | void) {
    const saved = dirty || !quote ? await save() : quote;
    if (!saved) return;
    try {
      await action(saved);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Something went wrong.");
    }
  }

  async function remove() {
    if (!quote) return;
    setDeleteOpen(false);
    try {
      await deleteQuote(quote.id);
      router.push("/quotes");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not delete the quote.");
    }
  }

  async function duplicate() {
    if (!quote) return;
    try {
      const copy = await duplicateQuote(quote.id);
      router.push(`/quotes/${copy.id}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not duplicate the quote.");
    }
  }

  async function markSent() {
    await withSaved(async (saved) => onSaved(await markQuoteSent(saved.id)));
  }

  const actions = quote ? quoteActions(quote, user) : { markSent: false, accept: false, cancel: false };
  const state = quote ? quoteStateInfo(quoteState(quote)) : null;
  const title = quote ? quote.quote_number : "New quote";

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-heading-05">
            {title}{" "}
            {state && <Tag type={state.tag}>{state.label}</Tag>}
            {quote?.status === "sent" && <Tag type="cyan">Sent</Tag>}
            {dirty && <Tag type="warm-gray">Unsaved changes</Tag>}
          </h1>
          <p className="cds--type-body-01">
            {quote ? `${quote.customer_name} · issued ${formatDate(quote.issue_date)}` : "Build the quote like a till sale."}
          </p>
        </div>
        <div className="firstout-catalogue-actions">
          {quote && editable && (
            <Button kind="danger--ghost" renderIcon={TrashCan} disabled={saving} onClick={() => { setError(null); setDeleteOpen(true); }}>
              Delete
            </Button>
          )}
          {quote && !editable && canMutate && (
            <Button kind="tertiary" renderIcon={Copy} onClick={() => void duplicate()}>Duplicate</Button>
          )}
          {quote && (
            <Button kind="ghost" renderIcon={View} disabled={saving || (dirty && !valid)}
              onClick={() => void withSaved((saved) => previewQuotePdf(saved.id, saved.quote_number))}>
              Preview
            </Button>
          )}
          {quote && (
            <Button kind="ghost" renderIcon={Download} disabled={saving || (dirty && !valid)}
              onClick={() => void withSaved((saved) => downloadQuotePdf(saved.id, saved.quote_number))}>
              Download PDF
            </Button>
          )}
          {actions.cancel && (
            <Button kind="danger--ghost" renderIcon={Close} disabled={saving} onClick={() => { setError(null); setCancelOpen(true); }}>
              Cancel quote
            </Button>
          )}
          {actions.markSent && (
            <Button kind="ghost" renderIcon={Send} disabled={saving || (dirty && !valid)} onClick={() => void markSent()}>
              Mark sent
            </Button>
          )}
          {actions.accept && (
            <Button kind="tertiary" renderIcon={Checkmark} disabled={saving || (dirty && !valid)}
              onClick={() => void withSaved(() => { setError(null); setAcceptOpen(true); })}>
              Accept
            </Button>
          )}
          {editable && canSell && (
            <Button kind="secondary" renderIcon={Purchase} disabled={saving || !valid}
              onClick={() => void withSaved((saved) => router.push(`/till?quote=${saved.id}`))}>
              Open in till
            </Button>
          )}
          {editable && (
            <Button disabled={saving || !valid || (!!quote && !dirty)} onClick={() => void save()}>
              {saving ? "Saving…" : "Save quote"}
            </Button>
          )}
        </div>
      </div>

      {error && (
        <ErrorNotice error={error} onClose={() => setError(null)} />
      )}

      {quote && !isQuoteOpen(quote) ? (
        <Stack gap={5}>
          <DocumentNotice
            kind="info"
            title={quote.status === "converted"
              ? "Converted to an invoice."
              : quote.status === "accepted"
                ? "Accepted into a sales order."
                : `This quote is ${quote.status}.`}
            subtitle="It can't be edited or deleted. Duplicate it to quote again."
          />
          {quote.status === "accepted" && (
            <div>
              <Button kind="tertiary" href={acceptedQuoteOrderLink(quote).href}>{acceptedQuoteOrderLink(quote).label}</Button>
            </div>
          )}
          {quote.converted_invoice_id && (
            <div>
              <Button kind="tertiary" href={`/invoices/${quote.converted_invoice_id}`}>
                Open {quote.converted_invoice_number ?? "invoice"}
              </Button>
            </div>
          )}
          <QuoteSummary quote={quote} />
        </Stack>
      ) : (
        <fieldset disabled={!editable} style={{ border: 0, padding: 0, margin: 0, minWidth: 0 }}>
          <CartEditor
            mode="quote"
            title="Quote lines"
            {...editor}
            addDisabled={!editable}
            colleagues={colleagues}
            colleaguesError={colleaguesError}
          >
            <TextInput
              id="quote-valid-until"
              labelText="Valid until"
              type="date"
              value={validUntil}
              onChange={(event) => { setValidUntil(event.target.value); setDirty(true); }}
              invalid={!validUntil}
              invalidText="Choose the last day this quote is valid."
              helperText="Usually 14 days from the issue date."
            />
            {editable && !valid && (
              <p className="cds--type-helper-text-01">
                Add a product{colleagues?.length ? " and choose a sales colleague" : ""} to save the quote.
              </p>
            )}
          </CartEditor>
        </fieldset>
      )}

      <ActionModal
        open={acceptOpen}
        heading={`Accept ${quote?.quote_number ?? "quote"}`}
        primaryText="Create sales order"
        primaryDisabled={!stock.locationId}
        onClose={() => setAcceptOpen(false)}
        onSubmit={async () => {
          if (!quote) return;
          const order = await acceptQuote(quote.id, { hold_stock: stock.holdStock, location_id: stock.locationId });
          setAcceptOpen(false);
          router.push(`/orders/${order.id}`);
        }}
      >
        <p>Creates a sales order with this quote&apos;s lines and prices. The quote becomes read-only.</p>
        <StockLocationFields idPrefix="accept-quote" value={stock} onChange={setStock} />
      </ActionModal>

      <ActionModal
        open={cancelOpen}
        danger
        heading={`Cancel ${quote?.quote_number ?? "quote"}?`}
        primaryText="Cancel quote"
        secondaryText="Keep quote"
        onClose={() => setCancelOpen(false)}
        onSubmit={async () => {
          if (!quote) return;
          const cancelled = await cancelQuote(quote.id);
          setCancelOpen(false);
          setDirty(false);
          onSaved(cancelled);
        }}
      >
        <p>The quote stays on record as cancelled and can no longer be edited, accepted or sold.</p>
        {dirty && <p><strong>Your unsaved changes are discarded.</strong></p>}
      </ActionModal>

      <Modal
        open={deleteOpen}
        danger
        modalHeading={`Delete ${quote?.quote_number ?? "quote"}?`}
        primaryButtonText="Delete"
        secondaryButtonText="Cancel"
        onRequestClose={() => setDeleteOpen(false)}
        onRequestSubmit={() => void remove()}
      >
        <p>This can&apos;t be undone. Converted quotes are never deleted.</p>
      </Modal>
    </Stack>
  );
}

/** A converted quote, read-only. */
function QuoteSummary({ quote }: { quote: Quote }) {
  return (
    <dl className="firstout-sale-summary">
      <SummaryRow label="Customer">{quote.customer_name}</SummaryRow>
      {quote.lines.map((line) => (
        <SummaryRow key={line.id} label={`${line.qty} × ${line.description} (${line.our_ref})`}>
          {Number(line.discount_percent) > 0 ? `${line.discount_percent}% off` : ""}
        </SummaryRow>
      ))}
      {quote.notes && <SummaryRow label="Note on quote">{quote.notes}</SummaryRow>}
      {quote.internal_note && <SummaryRow label="Internal note">{quote.internal_note}</SummaryRow>}
      <SummaryRow label="Total incl. VAT" total>{formatZarAmount(quote.total_inc_vat)}</SummaryRow>
    </dl>
  );
}
