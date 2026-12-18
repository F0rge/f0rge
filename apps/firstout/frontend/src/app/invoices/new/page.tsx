"use client";

import { normalizeMoneyInput, roundDecimalToCents } from "@/lib/money";
import { ErrorNotice } from "@/components/error-notice";
import {
  Button,
  Modal,
  NumberInput,
  RadioButton,
  RadioButtonGroup,
  Stack,
  TextInput,
} from "@carbon/react";
import { Add, TrashCan } from "@carbon/icons-react";
import { useRouter } from "next/navigation";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useState } from "react";

import { CartEditor, type CartLine } from "@/components/cart-editor";
import { useDocumentAction } from "@/components/document-page/document-page";
import { DocumentNotice, DocumentUnavailable } from "@/components/document-page/document-parts";
import { useSaleDraft } from "@/components/document-page/use-sale-draft";
import { PageLoading } from "@/components/page-loading";
import { PaymentMethodFields } from "@/components/payment-method-fields";
import {
  canMutateBooks,
  createInvoice,
  formatZarAmount,
  previewInvoicePrices,
  type CreateInvoiceLinePayload,
  type CustomerOption,
  type PriceListOption,
  type PaymentMethod,
  type SalesStaffOption,
  type SkuOption,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { quantityRuleRefusal } from "@/lib/sale-quantity-rule";
import { referenceQueries, useSaleReference } from "@/lib/queries";
import { rememberedColleague } from "@/lib/sales-staff";
import { alignPreviewLines, anyLineBlocked } from "@/lib/sale-preview";
import { addIsoDays, localIsoDate } from "@/lib/dates";

type Loaded = {
  skus: SkuOption[];
  customers: CustomerOption[];
  priceLists: PriceListOption[];
  termsDays: number;
};

/** A line for a service or item that isn't in the catalogue. */
type FreeLine = { key: string; description: string; qty: number; unitExVat: string };

export default function NewInvoicePage() {
  const { user } = useAuth();
  const canCreate = canMutateBooks(user);
  const reference = useSaleReference(canCreate);
  const settings = useQuery({ ...referenceQueries.settings, enabled: canCreate });
  const staff = useQuery({ ...referenceQueries.salesStaffOptions, enabled: canCreate });
  const loaded: Loaded | null = reference.data && settings.data
    ? { ...reference.data, termsDays: settings.data.payment_terms_days }
    : null;
  const failure = reference.error ?? settings.error;
  const loadError = failure && !loaded
    ? failure.message || "Could not load the invoice form."
    : null;
  const colleagues = staff.data ?? null;
  const colleaguesError = staff.isError;

  if (loadError) {
    return (
      <DocumentUnavailable
        heading="Create invoice"
        notice={<DocumentNotice kind="error" title="Could not load the invoice form" subtitle={loadError} />}
        back={{ href: "/invoices", label: "Back to invoices" }}
      />
    );
  }
  if (user && !canCreate) {
    return (
      <DocumentNotice
        kind="warning"
        title="You can't create invoices"
        subtitle="Creating invoices needs the books permission."
      />
    );
  }
  if (!loaded) return <PageLoading label="Loading invoice form…" />;
  return <InvoiceForm loaded={loaded} colleagues={colleagues} colleaguesError={colleaguesError} />;
}

function InvoiceForm({
  loaded, colleagues, colleaguesError,
}: {
  loaded: Loaded;
  colleagues: SalesStaffOption[] | null;
  colleaguesError: boolean;
}) {
  const router = useRouter();
  const [freeLines, setFreeLines] = useState<FreeLine[]>([]);
  const [freeOpen, setFreeOpen] = useState(false);
  // SKU lines first, in cart order, so the preview's lines line up with the cart.
  const toLines = useCallback((cart: CartLine[]): CreateInvoiceLinePayload[] => [
    ...cart.map((line) => ({
      description: line.sku.name,
      sku_id: line.sku.id,
      qty: line.qty,
      discount_percent: String(line.discountPercent),
    })),
    ...freeLines.map((line) => ({
      description: line.description,
      qty: line.qty,
      unit_ex_vat: line.unitExVat,
    })),
  ], [freeLines]);
  const { editor, lines, setRefusal } = useSaleDraft({
    reference: loaded,
    initial: () => ({ customerId: "", cart: [], salesStaffId: rememberedColleague(), notePrinted: "", noteInternal: "" }),
    toLines,
    previewPrices: previewInvoicePrices,
    pricingFailure: "Could not check the invoice prices.",
  });
  const { customerId, selectedCustomer, preview } = editor;
  const [issueDate, setIssueDate] = useState(localIsoDate);
  const [dueOverride, setDueOverride] = useState("");
  const [paid, setPaid] = useState(false);
  const [method, setMethod] = useState<PaymentMethod>("eft");
  const [reference, setReference] = useState("");
  const [paidOn, setPaidOn] = useState(localIsoDate);
  const [error, setError] = useState<string | null>(null);
  const { busy: saving, run } = useDocumentAction(setError);

  const termsDays = selectedCustomer?.payment_terms_days ?? loaded.termsDays;
  const dueDate = dueOverride || addIsoDays(issueDate, termsDays);
  const dueInvalid = dueDate < issueDate;
  const colleagueChosen = !colleagues?.length || colleagues.some((item) => item.id === editor.salesStaffId);
  const missing = [
    !customerId && "a customer",
    !lines.length && "at least one line",
    !colleagueChosen && "a sales colleague",
  ].filter((item): item is string => !!item);
  const valid = !missing.length && !!issueDate && !dueInvalid && (!paid || !!paidOn) && !anyLineBlocked(preview);

  async function create() {
    if (!valid || saving) return;
    await run("Could not create the invoice.", async () => {
      const created = await createInvoice({
        customer_id: customerId,
        issue_date: issueDate,
        lines,
        note_printed: editor.notePrinted.trim() || null,
        note_internal: editor.noteInternal.trim() || null,
        ...(dueOverride ? { due_date: dueOverride } : {}),
        sales_staff_id: editor.salesStaffId || null,
        payment: paid ? { tender: method, reference: reference.trim() || undefined, paid_on: paidOn } : null,
      });
      router.push(`/invoices/${created.id}`);
    }, { leaves: true, onError: (err) => setRefusal(quantityRuleRefusal(err)) });
  }

  // Free-text lines follow the cart's lines in the request, so their prices follow in the preview.
  const freePrices = alignPreviewLines(lines.map((line) => line.sku_id ?? null), preview).slice(editor.cart.length);
  const total = preview ? formatZarAmount(preview.total_inc_vat) : null;

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-heading-05">Create invoice</h1>
          <p className="cds--type-body-01">Tax invoices with VAT at the team&apos;s rate.</p>
        </div>
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      <CartEditor
        mode="invoice"
        title="Invoice lines"
        {...editor}
        colleagues={colleagues}
        colleaguesError={colleaguesError}
        lineCount={lines.length}
        afterLines={
          <Stack gap={4}>
            {freeLines.map((line, index) => (
              <div key={line.key} className="firstout-sale-summary__row">
                <div>
                  <p className="cds--type-heading-compact-01">{line.description}</p>
                  <p className="cds--type-helper-text-01">
                    Free-text line · {line.qty} × {formatZarAmount(line.unitExVat)} excl. VAT
                  </p>
                </div>
                <div style={{ display: "flex", alignItems: "center", gap: "0.5rem" }}>
                  <span className="cds--type-body-01">
                    {formatZarAmount(freePrices[index]?.inc_vat ?? null)}
                  </span>
                  <Button
                    kind="ghost"
                    size="sm"
                    hasIconOnly
                    renderIcon={TrashCan}
                    iconDescription={`Remove ${line.description}`}
                    onClick={() => setFreeLines((current) => current.filter((item) => item.key !== line.key))}
                  />
                </div>
              </div>
            ))}
            <div>
              <Button kind="ghost" size="sm" renderIcon={Add} onClick={() => { setError(null); setFreeOpen(true); }}>
                Add free-text line
              </Button>
            </div>
          </Stack>
        }
      >
        <TextInput
          id="invoice-issue-date"
          labelText="Issue date"
          type="date"
          value={issueDate}
          onChange={(event) => setIssueDate(event.target.value)}
          invalid={!issueDate}
          invalidText="Choose the issue date."
        />
        <TextInput
          id="invoice-due-date"
          labelText="Due date"
          type="date"
          value={dueDate}
          onChange={(event) => setDueOverride(event.target.value)}
          invalid={dueInvalid}
          invalidText="The due date can't be before the issue date."
          helperText={
            dueOverride
              ? "Set by hand."
              : selectedCustomer?.payment_terms_days != null
                ? `${termsDays}-day terms for ${selectedCustomer.name}.`
                : `${termsDays}-day default terms.`
          }
        />
        <RadioButtonGroup
          legendText="Payment"
          name="invoice-payment"
          orientation="vertical"
          valueSelected={paid ? "paid" : "account"}
          onChange={(value) => setPaid(value === "paid")}
        >
          <RadioButton
            id="invoice-payment-account"
            value="account"
            labelText="On account (unpaid): goes on the customer's statement; record payments later"
          />
          <RadioButton
            id="invoice-payment-paid"
            value="paid"
            labelText={total ? `Already paid: records a payment of ${total}` : "Already paid: records a payment of the total"}
          />
        </RadioButtonGroup>
        {paid ? (
          <Stack gap={5}>
            <PaymentMethodFields
              idPrefix="invoice-new-payment"
              method={method}
              reference={reference}
              onMethodChange={setMethod}
              onReferenceChange={setReference}
            />
            <TextInput
              id="invoice-paid-on"
              labelText="Paid on"
              type="date"
              value={paidOn}
              onChange={(event) => setPaidOn(event.target.value)}
              invalid={!paidOn}
              invalidText="Choose the payment date."
            />
          </Stack>
        ) : null}
        {missing.length ? (
          <p className="cds--type-helper-text-01">
            To create the invoice, add {missing.join(", ").replace(/, ([^,]*)$/, " and $1")}.
          </p>
        ) : null}
        <div className="firstout-catalogue-actions">
          <Button kind="secondary" href="/invoices">Cancel</Button>
          <Button disabled={!valid || saving} onClick={() => void create()}>
            {saving ? "Creating…" : "Create invoice"}
          </Button>
        </div>
      </CartEditor>

      {freeOpen ? (
        <FreeLineModal
          onClose={() => setFreeOpen(false)}
          onAdd={(line) => {
            setFreeLines((current) => [...current, line]);
            setFreeOpen(false);
          }}
        />
      ) : null}
    </Stack>
  );
}

function FreeLineModal({ onAdd, onClose }: { onAdd: (line: FreeLine) => void; onClose: () => void }) {
  const [description, setDescription] = useState("");
  const [qty, setQty] = useState<number | "">(1);
  const [unit, setUnit] = useState("");
  const unitValue = roundDecimalToCents(normalizeMoneyInput(unit));
  const unitValid = unitValue !== null && unitValue !== "0.00" && !unitValue.startsWith("-");
  const qtyValid = typeof qty === "number" && Number.isInteger(qty) && qty >= 1;
  const unitInvalid = unit.trim() !== "" && !unitValid;
  const ok = !!description.trim() && qtyValid && unitValid;
  return (
    <Modal
      open
      size="sm"
      modalLabel="Invoice lines"
      modalHeading="Add free-text line"
      primaryButtonText="Add line"
      secondaryButtonText="Cancel"
      primaryButtonDisabled={!ok}
      onRequestClose={onClose}
      onRequestSubmit={() => {
        if (!ok || unitValue === null || typeof qty !== "number") return;
        onAdd({ key: crypto.randomUUID(), description: description.trim(), qty, unitExVat: unitValue });
      }}
    >
      <Stack gap={5}>
        <TextInput
          id="free-line-description"
          labelText="Description"
          helperText="For services or items that aren't in the catalogue."
          maxLength={512}
          value={description}
          onChange={(event) => setDescription(event.target.value)}
          data-modal-primary-focus
        />
        <NumberInput
          id="free-line-qty"
          label="Qty"
          min={1}
          step={1}
          value={qty}
          invalid={!qtyValid}
          invalidText="Enter a whole number of 1 or more."
          onChange={(_, { value }) => setQty(value === "" ? "" : Number(value))}
        />
        <TextInput
          id="free-line-unit"
          labelText="Unit ex VAT"
          inputMode="decimal"
          value={unit}
          onChange={(event) => setUnit(event.target.value)}
          invalid={unitInvalid}
          invalidText="Enter a positive amount, for example 1 234.50."
        />
      </Stack>
    </Modal>
  );
}
