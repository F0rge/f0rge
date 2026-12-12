"use client";

import { formatCurrencyAmount, normalizeMoneyInput } from "@/lib/money";
import { currentForWrite } from "@/lib/query-client";
import {
  Button,
  Checkbox,
  InlineNotification,
  Modal,
  RadioButton,
  RadioButtonGroup,
  Select,
  SelectItem,
  Stack,
  Tag,
  TextArea,
  TextInput,
} from "@carbon/react";
import Link from "next/link";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { GuardedDraftModal } from "@/components/guarded-draft-modal";
import { useRef, useState } from "react";

import { BooksHistory } from "@/components/books-history";
import { KpiStrip } from "@/components/kpi-strip";
import { PaymentMethodFields, paymentMethodLabel } from "@/components/payment-method-fields";
import {
  RecordDetail,
  RecordDetails,
  RecordWorkspace,
  type RecordWorkspaceAdapter,
} from "@/components/record-workspace";
import {
  applyMoneyOnAccount,
  canMutateBooks,
  createPayment,
  downloadPaymentPdf,
  formatFxGainLoss,
  formatZarAmount,
  getPaymentSummary,
  listAccountOptions,
  listCustomerOptions,
  listOpenPaymentDocuments,
  listSupplierOptions,
  undoMoneyOnAccountApplication,
  voidPayment,
  type Payment,
  type PaymentAllocation,
  type PaymentDirection,
  type PaymentMethod,
  type PaymentOpenDocument,
  type PaymentSummary,
} from "@/lib/api";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { partialPaymentError } from "@/lib/payment-status";
import { workspaceIdentity } from "@/lib/record-workspace";
import { formatDate, localIsoDate } from "@/lib/dates";

function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? "" : "s"}`;
}

function documentHref(payment: Payment): string | null {
  if (payment.invoice_id) return `/invoices/${payment.invoice_id}`;
  if (payment.bill_id) return `/bills/${payment.bill_id}`;
  return null;
}

function PaymentStatusTag({ payment }: { payment: Payment }) {
  if (payment.is_voided) return <Tag type="red" size="sm">Voided</Tag>;
  if (payment.is_reconciled) return <Tag type="green" size="sm">Reconciled</Tag>;
  return <Tag type="outline" size="sm">Unreconciled</Tag>;
}

function AgainstLink({ payment }: { payment: Payment }) {
  const href = documentHref(payment);
  return href ? <Link href={href}>{payment.document_number ?? "Open"}</Link> : <>—</>;
}

const adapter = {
  resource: "payments",
  title: "Payments",
  singular: "payment",
  breadcrumb: "Books",
  description: "Recorded cash movements. Record a payment here or from an invoice or bill.",
  defaultSort: "-paid_on",
  lifecycle: { activeLabel: "Active", archivedLabel: "Voided" },
  columns: [
    { key: "payment_number", label: "Number", sortable: true, render: (item) => item.payment_number },
    { key: "direction", label: "Direction", render: (item) => (item.direction === "in" ? "In" : "Out") },
    { key: "party_name", label: "Party", sortable: true, render: (item) => item.party_name ?? "—" },
    { key: "document_number", label: "Against", sortable: true, render: (item) => <AgainstLink payment={item} /> },
    { key: "amount", label: "Amount", numeric: true, sortable: true, render: (item) => formatCurrencyAmount(item.amount, item.currency) },
    { key: "currency", label: "Currency", render: (item) => item.currency },
    { key: "amount_zar", label: "ZAR", numeric: true, sortable: true, render: (item) => formatZarAmount(item.amount_zar) },
    { key: "fx_gain_loss_zar", label: "FX gain/loss", numeric: true, render: (item) => formatFxGainLoss(item.fx_gain_loss_zar) },
    { key: "paid_on", label: "Paid on", sortable: true, render: (item) => formatDate(item.paid_on) },
    { key: "bank_account_code", label: "Bank account", render: (item) => item.bank_account_code ?? "—" },
    { key: "amount_on_account", label: "On account", numeric: true, render: (item) => Number(item.amount_on_account) > 0 ? formatZarAmount(item.amount_on_account ?? "0") : "—" },
    { key: "tender", label: "Method", render: (item) => paymentMethodLabel(item.tender) },
    { key: "reference", label: "Reference", render: (item) => item.reference ?? "—" },
    { key: "is_reconciled", label: "Reconciled", render: (item) => <PaymentStatusTag payment={item} /> },
  ],
  filters: [
    {
      key: "direction",
      label: "Direction",
      type: "enum",
      quick: true,
      allLabel: "All directions",
      options: [
        { value: "in", label: "In" },
        { value: "out", label: "Out" },
      ],
    },
    {
      key: "tender",
      label: "Method",
      type: "enum",
      quick: true,
      allLabel: "All methods",
      options: [
        { value: "eft", label: "EFT" },
        { value: "card", label: "Card" },
        { value: "cash", label: "Cash" },
        { value: "other", label: "Other" },
        { value: "deposit", label: "Deposit" },
      ],
    },
    { key: "is_reconciled", label: "Reconciled", type: "boolean", quick: true, allLabel: "Any" },
    { key: "party_name", label: "Party", type: "text" },
    { key: "reference", label: "Reference", type: "text" },
    { key: "paid_on", label: "Paid on", type: "date" },
    { key: "amount_zar", label: "ZAR", type: "number" },
  ],
  getTitle: (item) => item.payment_number,
  getSubtitle: (item) =>
    [item.direction === "in" ? "Received" : "Paid", item.party_name].filter(Boolean).join(" · "),
} satisfies RecordWorkspaceAdapter<Payment>;

export default function PaymentsPage() {
  const { user } = useAuth();
  return <PaymentsContent key={workspaceIdentity(user)} />;
}

function PaymentsContent() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const client = useQueryClient();
  const [refreshKey, setRefreshKey] = useState(0);
  const summaryQuery = useQuery({ queryKey: ["payments", "summary"], queryFn: getPaymentSummary, enabled: Boolean(user) });
  const summary: PaymentSummary | null | undefined = summaryQuery.data ?? (summaryQuery.isError ? null : undefined);
  const { error, setError } = usePageError(summaryQuery.error, "Failed to load payment totals.");
  const [notice, setNotice] = useState<string | null>(null);
  const [recording, setRecording] = useState(false);
  const [voiding, setVoiding] = useState<Payment | null>(null);
  const [applying, setApplying] = useState<Payment | null>(null);
  const { confirm, confirmation } = useActionConfirmation();
  const modalLauncher = useRef<HTMLElement | null>(null);

  function closeModal(close: () => void) {
    close();
    requestAnimationFrame(() => modalLauncher.current?.focus());
  }

  function askToUndo(element: HTMLElement, payment: Payment, allocation: PaymentAllocation) {
    confirm(element, {
      heading: "Undo this application?",
      description: `${formatZarAmount(allocation.amount)} will go back on account and reopen that amount on ${allocation.document_number}.`,
      primaryText: "Undo application",
      danger: true,
      onSubmit: async () => {
        await undoMoneyOnAccountApplication(payment.id, allocation.id);
        changed("Application undone. The money is on account again.");
      },
    });
  }

  function changed(message: string) {
    setNotice(message);
    setRefreshKey((value) => value + 1);
    void client.invalidateQueries({ queryKey: ["payments"] });
    void client.invalidateQueries({ queryKey: ["invoices"] });
    void client.invalidateQueries({ queryKey: ["bills"] });
    void client.invalidateQueries({ queryKey: ["reports"] });
  }

  async function handleDownload(payment: Payment) {
    setError(null);
    try {
      await downloadPaymentPdf(payment.id, payment.payment_number);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download payment receipt.");
    }
  }

  return (
    <Stack gap={6}>
      {error ? (
        <InlineNotification kind="error" title="Error" subtitle={error} onCloseButtonClick={() => setError(null)} lowContrast />
      ) : null}
      {notice ? (
        <InlineNotification kind="success" title="Done" subtitle={notice} onCloseButtonClick={() => setNotice(null)} lowContrast />
      ) : null}

      <RecordWorkspace<Payment>
        adapter={adapter}
        refreshKey={refreshKey}
        onCreate={canMutate ? () => {
          modalLauncher.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
          setRecording(true);
        } : undefined}
        createLabel="Record payment"
        summary={
          <KpiStrip
            label="Payment totals"
            count={3}
            items={
              summary && [
                {
                  label: "Received this month",
                  value: formatZarAmount(summary.received_this_month_zar),
                  sub: plural(summary.received_this_month_count, "payment"),
                },
                {
                  label: "Paid out this month",
                  value: formatZarAmount(summary.paid_this_month_zar),
                  sub: plural(summary.paid_this_month_count, "payment"),
                },
                {
                  label: "Unreconciled",
                  value: String(summary.unreconciled_count),
                  sub: `${formatZarAmount(summary.unreconciled_net_zar)} net`,
                  warn: summary.unreconciled_count > 0,
                },
              ]
            }
          />
        }
        renderDetails={(item) => {
          const href = documentHref(item);
          const applications = (item.allocations ?? []).filter((row) => row.applied_on && !row.reversed_at);
          return (
            <Stack gap={5}>
              {item.is_voided ? (
                <InlineNotification
                  kind="warning"
                  title="Voided"
                  subtitle={`${item.voided_at ? formatDate(item.voided_at) : ""}. ${item.void_reason ?? ""}`}
                  hideCloseButton
                  lowContrast
                />
              ) : null}
              <RecordDetails>
                <RecordDetail label="Direction">
                  {item.direction === "in" ? "Received from a customer" : "Paid to a supplier"}
                </RecordDetail>
                <RecordDetail label={item.direction === "in" ? "Customer" : "Supplier"}>{item.party_name}</RecordDetail>
                <RecordDetail label="Against"><AgainstLink payment={item} /></RecordDetail>
                <RecordDetail label="Paid on">{formatDate(item.paid_on)}</RecordDetail>
                <RecordDetail label={item.direction === "in" ? "Paid into" : "Paid from"}>{item.bank_account_code ?? "—"}</RecordDetail>
                <RecordDetail label="Method">{paymentMethodLabel(item.tender)}</RecordDetail>
                <RecordDetail label="Reference">{item.reference}</RecordDetail>
                <RecordDetail label="Amount">
                  {formatCurrencyAmount(item.amount, item.currency)}
                  {item.currency !== "ZAR" ? ` (${formatZarAmount(item.amount_zar)} at ${item.fx_to_zar})` : ""}
                </RecordDetail>
                {Number(item.amount_on_account) > 0 ? (
                  <RecordDetail label="On account">{formatZarAmount(item.amount_on_account ?? "0")}</RecordDetail>
                ) : null}
                <RecordDetail label="Status"><PaymentStatusTag payment={item} /></RecordDetail>
              </RecordDetails>
              {item.allocations?.length ? (
                <ul aria-label="Allocations">
                  {item.allocations.map((row) => (
                    <li key={row.id}>
                      <Link href={row.invoice_id ? `/invoices/${row.invoice_id}` : `/bills/${row.bill_id}`}>{row.document_number}</Link>
                      {" · "}{formatCurrencyAmount(row.amount, item.currency)}
                      {row.applied_on ? ` · Applied ${formatDate(row.applied_on)}` : ""}
                      {row.reversed_at ? " · Undone" : ""}
                      {canMutate && row.applied_on && !row.reversed_at ? (
                        <Button kind="ghost" size="sm" onClick={(event) => askToUndo(event.currentTarget, item, row)}>
                          Undo application
                        </Button>
                      ) : null}
                    </li>
                  ))}
                </ul>
              ) : null}
              <div style={{ display: "flex", flexWrap: "wrap", gap: "0.5rem" }}>
                <Button kind="tertiary" size="sm" onClick={() => void handleDownload(item)}>
                  Download receipt
                </Button>
                {href ? (
                  <Button as={Link} kind="ghost" size="sm" href={href}>
                    Open {item.invoice_id ? "invoice" : "bill"}
                  </Button>
                ) : null}
                {canMutate && Number(item.amount_on_account) > 0 ? (
                  <Button kind="tertiary" size="sm" onClick={(event) => { modalLauncher.current = event.currentTarget; setApplying(item); }}>Apply money on account</Button>
                ) : null}
                {canMutate && !item.is_voided ? (
                  <Button
                    kind="danger--tertiary"
                    size="sm"
                    disabled={item.is_reconciled || applications.length > 0}
                    title={item.is_reconciled ? "Reconciled payments cannot be voided" : applications.length ? "Undo applications before voiding this payment" : undefined}
                    onClick={() => setVoiding(item)}
                  >
                    Void
                  </Button>
                ) : null}
              </div>
              <BooksHistory documentType="payment" documentId={item.id} />
            </Stack>
          );
        }}
      />

      {recording ? (
        <RecordPaymentModal
          onClose={() => closeModal(() => setRecording(false))}
          onRecorded={(payment) => {
            closeModal(() => setRecording(false));
            changed(`Payment ${payment.payment_number} recorded.`);
          }}
        />
      ) : null}
      {applying ? (
        <ApplyOnAccountModal
          payment={applying}
          onClose={() => closeModal(() => setApplying(null))}
          onApplied={() => {
            closeModal(() => setApplying(null));
            changed("Money on account applied to the invoice.");
          }}
        />
      ) : null}
      {confirmation}
      {voiding ? (
        <VoidPaymentModal
          payment={voiding}
          onClose={() => setVoiding(null)}
          onVoided={(payment) => {
            setVoiding(null);
            changed(`Payment ${payment.payment_number} voided.`);
          }}
        />
      ) : null}
    </Stack>
  );
}

function enteredCents(value: string): number {
  return Math.round(Number(normalizeMoneyInput(value) ?? 0) * 100);
}

function RecordPaymentModal({
  onClose,
  onRecorded,
}: {
  onClose: () => void;
  onRecorded: (payment: Payment) => void;
}) {
  const [direction, setDirection] = useState<PaymentDirection>("in");
  const [partyId, setPartyId] = useState("");
  const [accountId, setAccountId] = useState<string | null>(null);
  const [portions, setPortions] = useState<Record<string, string>>({});
  const [enteredAmount, setEnteredAmount] = useState<string | null>(null);
  const [enteredFx, setEnteredFx] = useState<string | null>(null);
  const [initialDate] = useState(localIsoDate);
  const [paidOn, setPaidOn] = useState(initialDate);
  const [method, setMethod] = useState<PaymentMethod>("eft");
  const [reference, setReference] = useState("");
  const [saving, setSaving] = useState(false);
  const documentsQuery = useQuery({
    queryKey: ["payments", "open-documents", direction],
    queryFn: () => listOpenPaymentDocuments(direction),
  });
  const partiesQuery = useQuery<{ id: string; name: string }[]>({
    queryKey: ["payments", "parties", direction],
    queryFn: () => direction === "in" ? listCustomerOptions() : listSupplierOptions(),
  });
  const accountsQuery = useQuery({ queryKey: ["accounts", "options"], queryFn: listAccountOptions });
  const accounts = (accountsQuery.data ?? []).filter((entry) => entry.is_bank && !entry.is_archived);
  const defaultAccount = accounts.find((entry) => entry.code === "1100")?.id ?? "";
  const selectedAccount = accountId ?? defaultAccount;
  const available = (documentsQuery.data ?? []).filter((row) => row.party_id === partyId);
  const selected = available.filter((row) => Object.hasOwn(portions, row.document_id));
  const first = selected[0];
  const currency = first?.currency ?? "ZAR";
  const foreign = currency !== "ZAR";
  const automaticFx = first?.fx_to_zar ?? "";
  const fx = enteredFx ?? automaticFx;
  const allocated = selected.reduce((sum, row) => sum + enteredCents(portions[row.document_id]), 0);
  const automaticAmount = allocated ? (allocated / 100).toFixed(2) : "";
  const amount = enteredAmount ?? automaticAmount;
  const dirty = direction !== "in" || !!partyId || selectedAccount !== defaultAccount ||
    Object.keys(portions).length > 0 || amount !== automaticAmount || fx !== automaticFx ||
    paidOn !== initialDate || method !== "eft" || !!reference;
  const remaining = enteredCents(amount) - allocated;
  const optionsReady = currentForWrite(documentsQuery) && currentForWrite(partiesQuery) && currentForWrite(accountsQuery);
  const { error, setError } = usePageError(
    documentsQuery.error ?? partiesQuery.error ?? accountsQuery.error,
    "Failed to load payment options.",
  );

  function pickParty(id: string) {
    const matches = (documentsQuery.data ?? []).filter((row) => row.party_id === id);
    setPartyId(id);
    setPortions(matches.length === 1 ? { [matches[0].document_id]: matches[0].outstanding_foreign } : {});
    setEnteredAmount(null);
    setEnteredFx(null);
  }

  function toggle(document: PaymentOpenDocument, checked: boolean) {
    const next = { ...portions };
    if (checked) next[document.document_id] = document.outstanding_foreign;
    else delete next[document.document_id];
    setPortions(next);
    if (!Object.keys(next).length) setEnteredFx(null);
  }

  async function submit() {
    if (!optionsReady || !partyId || !selectedAccount || saving) return;
    const normalized = normalizeMoneyInput(amount);
    if (!normalized || enteredCents(amount) <= 0) {
      setError("Enter a positive payment amount.");
      return;
    }
    for (const row of selected) {
      const problem = partialPaymentError({
        amount: portions[row.document_id], balance: row.outstanding_foreign,
        documentNumber: row.number, currency,
      });
      if (problem) {
        setError(problem);
        return;
      }
    }
    if (remaining < 0 || (direction === "out" && remaining !== 0)) {
      setError(remaining < 0 ? "Allocations exceed the payment amount." : "Allocate the full amount to bills.");
      return;
    }
    if (foreign && !(Number(fx) > 0)) {
      setError("Enter the rate your bank used.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const payment = await createPayment({
        direction,
        party_id: partyId,
        allocations: selected.map((row) => ({
          document_id: row.document_id,
          amount: normalizeMoneyInput(portions[row.document_id]) ?? portions[row.document_id],
        })),
        amount: normalized,
        currency,
        paid_on: paidOn,
        bank_account_id: selectedAccount,
        fx_to_zar: foreign ? fx.trim() : undefined,
        tender: method,
        reference: reference.trim() || undefined,
      });
      onRecorded(payment);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to record payment.");
      setSaving(false);
    }
  }

  return (
    <GuardedDraftModal open dirty={dirty} busy={saving} modalHeading="Record payment" primaryButtonText={saving ? "Recording…" : "Record payment"}
      secondaryButtonText="Cancel" primaryButtonDisabled={!optionsReady || saving || !partyId || !selectedAccount || !amount.trim() || !paidOn}
      onRequestClose={onClose} onRequestSubmit={() => void submit()}
      hasScrollingContent
    >
      <Stack gap={5}>
        {error ? <InlineNotification kind="error" title="Could not record" subtitle={error} hideCloseButton lowContrast /> : null}
        <RadioButtonGroup legendText="Direction" name="payment-direction" valueSelected={direction}
          onChange={(value) => { setDirection(value === "out" ? "out" : "in"); pickParty(""); }} orientation="horizontal"
        >
          <RadioButton id="payment-direction-in" value="in" labelText="Received from a customer" />
          <RadioButton id="payment-direction-out" value="out" labelText="Paid to a supplier" />
        </RadioButtonGroup>
        <Select id="payment-party" labelText={direction === "in" ? "Customer" : "Supplier"}
          value={partyId} disabled={!optionsReady} onChange={(event) => pickParty(event.target.value)}
        >
          <SelectItem value="" text={direction === "in" ? "Choose a customer" : "Choose a supplier"} />
          {(partiesQuery.data ?? []).map((party) => <SelectItem key={party.id} value={party.id} text={party.name} />)}
        </Select>
        {partyId ? (
          <fieldset>
            <legend>{direction === "in" ? "Invoices" : "Bills"} with a balance owing</legend>
            <Stack gap={3}>
              {!available.length ? <p>{direction === "in" ? "No invoices are owing. You can keep the payment on account." : "No bills are owing."}</p> : null}
              {available.map((row) => {
                const checked = Object.hasOwn(portions, row.document_id);
                return (
                  <Stack key={row.document_id} gap={2}>
                    <Checkbox id={`payment-document-${row.document_id}`} checked={checked}
                      disabled={Boolean(first && row.currency !== currency)}
                      labelText={`${row.number} · ${formatCurrencyAmount(row.outstanding_foreign, row.currency)} owing`}
                      onChange={(_, { checked }) => toggle(row, checked)}
                    />
                    {checked ? <TextInput id={`payment-portion-${row.document_id}`} labelText={`Amount for ${row.number}`}
                      inputMode="decimal" value={portions[row.document_id]}
                      onChange={(event) => setPortions({ ...portions, [row.document_id]: event.target.value })}
                    /> : null}
                  </Stack>
                );
              })}
            </Stack>
          </fieldset>
        ) : null}
        <TextInput id="payment-amount" inputMode="decimal" labelText={`Payment amount (${currency})`} value={amount}
          onChange={(event) => setEnteredAmount(event.target.value)} />
        {partyId ? (
          <p aria-live="polite">
            Allocated {formatCurrencyAmount((allocated / 100).toFixed(2), currency)} of {formatCurrencyAmount((enteredCents(amount) / 100).toFixed(2), currency)}.
            {direction === "in" && remaining > 0 ? ` ${formatZarAmount((remaining / 100).toFixed(2))} stays on account.` : ""}
          </p>
        ) : null}
        {foreign ? (
          <TextInput id="payment-fx" labelText={`FX rate, ${currency} to ZAR`}
            helperText="Use the exchange rate your bank applied." value={fx}
            onChange={(event) => setEnteredFx(event.target.value)}
          />
        ) : null}
        <Select id="payment-bank-account" labelText={direction === "in" ? "Paid into" : "Paid from"}
          value={selectedAccount} onChange={(event) => setAccountId(event.target.value)}
        >
          <SelectItem value="" text="Choose a bank or cash account" />
          {accounts.map((entry) => <SelectItem key={entry.id} value={entry.id} text={`${entry.code} ${entry.name}`} />)}
        </Select>
        <TextInput id="payment-date" labelText="Paid on" type="date" value={paidOn}
          onChange={(event) => setPaidOn(event.target.value)} />
        <PaymentMethodFields idPrefix="payment" method={method} reference={reference}
          onMethodChange={setMethod} onReferenceChange={setReference} />
      </Stack>
    </GuardedDraftModal>
  );
}

function ApplyOnAccountModal({ payment, onClose, onApplied }: {
  payment: Payment;
  onClose: () => void;
  onApplied: () => void;
}) {
  const [invoiceId, setInvoiceId] = useState("");
  const [amount, setAmount] = useState("");
  const [appliedOn, setAppliedOn] = useState(localIsoDate());
  const [saving, setSaving] = useState(false);
  const documentsQuery = useQuery({
    queryKey: ["payments", "open-documents", "in"],
    queryFn: () => listOpenPaymentDocuments("in"),
  });
  const invoices = (documentsQuery.data ?? []).filter((row) => row.party_id === payment.party_id);
  const { error, setError } = usePageError(documentsQuery.error, "Failed to load open invoices.");

  async function submit() {
    if (!invoiceId || !currentForWrite(documentsQuery) || saving) return;
    setSaving(true);
    setError(null);
    try {
      await applyMoneyOnAccount(payment.id, {
        invoice_id: invoiceId, amount: normalizeMoneyInput(amount) ?? amount, applied_on: appliedOn,
      });
      onApplied();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not apply money on account.");
      setSaving(false);
    }
  }

  return (
    <Modal open modalHeading="Apply money on account" modalLabel={payment.payment_number}
      primaryButtonText={saving ? "Applying…" : "Apply"} secondaryButtonText="Cancel"
      primaryButtonDisabled={!invoiceId || !amount.trim() || !appliedOn || saving || !currentForWrite(documentsQuery)}
      onRequestClose={() => { if (!saving) onClose(); }} onRequestSubmit={() => void submit()}
    >
      <Stack gap={5}>
        {error ? <InlineNotification kind="error" title="Could not apply" subtitle={error} hideCloseButton lowContrast /> : null}
        <p>{payment.party_name} has {formatZarAmount(payment.amount_on_account ?? "0")} on this payment.</p>
        <Select id="apply-invoice" labelText="Invoice" value={invoiceId} onChange={(event) => {
          const id = event.target.value;
          const invoice = invoices.find((row) => row.document_id === id);
          setInvoiceId(id);
          setAmount(invoice ? Math.min(Number(invoice.outstanding_foreign), Number(payment.amount_on_account)).toFixed(2) : "");
        }}>
          <SelectItem value="" text={documentsQuery.isPending ? "Loading…" : invoices.length ? "Choose an invoice" : "No invoices are owing"} />
          {invoices.map((row) => <SelectItem key={row.document_id} value={row.document_id}
            text={`${row.number} · ${formatZarAmount(row.outstanding_foreign)} owing`} />)}
        </Select>
        <TextInput id="apply-amount" labelText="Amount (ZAR)" inputMode="decimal" value={amount}
          onChange={(event) => setAmount(event.target.value)} />
        <TextInput id="apply-date" labelText="Application date" type="date" value={appliedOn}
          onChange={(event) => setAppliedOn(event.target.value)} />
      </Stack>
    </Modal>
  );
}

function VoidPaymentModal({
  payment,
  onClose,
  onVoided,
}: {
  payment: Payment;
  onClose: () => void;
  onVoided: (payment: Payment) => void;
}) {
  const [reason, setReason] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    setSaving(true);
    setError(null);
    try {
      onVoided(await voidPayment(payment.id, reason.trim()));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to void payment.");
      setSaving(false);
    }
  }

  return (
    <Modal
      open
      danger
      size="sm"
      modalLabel={payment.payment_number}
      modalHeading="Void this payment?"
      primaryButtonText={saving ? "Voiding…" : "Void payment"}
      secondaryButtonText="Cancel"
      primaryButtonDisabled={saving || !reason.trim()}
      onRequestClose={() => {
        if (!saving) onClose();
      }}
      onRequestSubmit={() => void submit()}
    >
      <Stack gap={5}>
        {error ? <InlineNotification kind="error" title="Could not void" subtitle={error} hideCloseButton lowContrast /> : null}
        <p>
          Voiding keeps the payment on record, reverses its ledger entry and reopens any balances it paid.
          You can&apos;t undo a void.
        </p>
        <TextArea
          id="void-reason"
          labelText="Reason"
          helperText="Required. For example: EFT bounced, captured twice."
          rows={2}
          maxLength={500}
          value={reason}
          onChange={(event) => setReason(event.target.value)}
        />
      </Stack>
    </Modal>
  );
}
