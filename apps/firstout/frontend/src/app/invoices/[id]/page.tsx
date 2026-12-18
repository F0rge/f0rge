"use client";

import { normalizeMoneyInput } from "@/lib/money";
import { LoadingTableRows } from "@/components/page-loading";
import { StaffImage } from "@/components/staff-image";

import {
  Button,
  Modal,
  OverflowMenu,
  OverflowMenuItem,
  Select,
  SelectItem,
  SkeletonText,
  Stack,
  Tag,
  TableContainer,
  TextArea,
  TextInput,
} from "@carbon/react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { useQuery, type QueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { ArchiveInvoiceModal } from "@/components/archive-invoice-modal";
import { BooksHistory } from "@/components/books-history";
import {
  createDocumentPage,
  DocumentLoading,
  DocumentTitle,
  useDocumentAction,
  type DocumentPageProps,
} from "@/components/document-page/document-page";
import { DocumentNotice, DocumentTable, ImportedHistoryNotice, textFields } from "@/components/document-page/document-parts";
import { PaymentMethodFields, paymentMethodLabel } from "@/components/payment-method-fields";
import {
  INVOICE_NOTE_MAX,
  canMutateBooks,
  createCreditNote,
  createPayment,
  downloadInvoicePdf,
  formatZarAmount,
  getCustomer,
  getInvoice,
  invoiceAction,
  settingsLogoUrl,
  listCreditNotes,
  updateInvoiceNote,
  updateInvoiceSalesStaff,
  listPayments,
  vatPercentLabel,
  type AuthUser,
  type Payment,
  type PaymentMethod,
} from "@/lib/api";
import { referenceQueries } from "@/lib/queries";
import { formatDiscount } from "@/lib/sale-preview";
import { formatDate, localIsoDate } from "@/lib/dates";
import { formatArchiveCurrency, formatSettlementAmount } from "@/lib/source-history";
import { invoiceBalance, invoiceStatusTag, partialPaymentError } from "@/lib/payment-status";

async function loadInvoice(id: string, client: QueryClient) {
  const invoice = await getInvoice(id);
  if (invoice.is_archive) return { invoice };
  const [customer, creditNotes, companySettings, payments] = await Promise.all([
    getCustomer(invoice.customer_id),
    listCreditNotes({ invoice_id: invoice.id, limit: 1 }),
    client.fetchQuery(referenceQueries.settings),
    listPayments({ invoice_id: invoice.id, limit: 100 }),
  ]);
  return {
    invoice,
    customer,
    creditNote: creditNotes.items.find((entry) => entry.invoice_id === invoice.id),
    companySettings,
    payments: payments.items,
  };
}

type InvoiceData = Awaited<ReturnType<typeof loadInvoice>>;

/** Loads beside the invoice, so the field does not arrive after it. */
function useColleagues(_: InvoiceData | undefined, user: AuthUser | null) {
  return { colleagues: useQuery({ ...referenceQueries.salesStaffOptions, enabled: canMutateBooks(user) }).data ?? null };
}

export default createDocumentPage({
  queryKey: (id) => ["invoices", "detail", id],
  load: loadInvoice,
  loadFailure: "Failed to load invoice.",
  refreshes: [["invoices"], ["books-events"]],
  useRelated: useColleagues,
  Loading: InvoiceLoading,
  top: { back: { href: "/invoices", label: "Back to invoices" }, Heading: InvoiceHeading },
  Missing: () => <DocumentNotice kind="error" title="Not found" subtitle="Invoice could not be loaded." />,
  Page: InvoiceDetail,
});

function InvoiceHeading({ data: { invoice } }: { data: InvoiceData }) {
  const statusTag = invoiceStatusTag(invoice);
  return (
    <DocumentTitle
      number={invoice.invoice_number}
      party={<>{invoice.customer_name} · Issued {formatDate(invoice.issue_date)}</>}
    >
      <Tag type={statusTag.type} size="sm">{statusTag.label}</Tag>
      {invoice.is_archived ? <Tag type="outline" size="sm">Archived</Tag> : null}
    </DocumentTitle>
  );
}

function InvoiceLoading({ user }: { user: AuthUser | null }) {
  return (
    <DocumentLoading
      label="Loading invoice…"
      actionWidths={canMutateBooks(user) ? ["9rem", "8rem", "10rem"] : ["9rem", "8rem"]}
    >
      <section className="firstout-tax-invoice">
        <div className="firstout-tax-invoice__header" aria-hidden="true">
          <SkeletonText heading width="10rem" />
          <SkeletonText paragraph lineCount={2} width="9rem" />
        </div>
        <div className="firstout-tax-invoice__parties">
          {["Seller", "Buyer"].map((party) => (
            <div key={party}>
              <p className="cds--type-label-01">{party}</p>
              <SkeletonText paragraph lineCount={3} width="75%" />
            </div>
          ))}
        </div>
        <TableContainer title="Line items">
          <LoadingTableRows
            columns={["Description", "Qty", "Unit", "Discount", "Ex VAT", "VAT", "Inc VAT"]}
          />
        </TableContainer>
        <div className="firstout-tax-invoice__totals" aria-hidden="true">
          <SkeletonText paragraph lineCount={3} width="10rem" />
        </div>
      </section>
      <TableContainer title="Payments" description="Money received against this invoice">
        <LoadingTableRows columns={["Number", "Paid on", "Amount", "Reconciled"]} rows={2} />
      </TableContainer>
    </DocumentLoading>
  );
}

function InvoiceDetail({
  data, visible, related: { colleagues }, user, current, busy, run, refresh, save, setError, setSuccess, messages,
}: DocumentPageProps<InvoiceData, ReturnType<typeof useColleagues>>) {
  const { invoice, customer, creditNote, companySettings, payments = [] } = data;
  const router = useRouter();
  // The invoices list opens Record payment or Issue credit note here with ?action=.
  const requestedAction = useSearchParams().get("action");
  const canMutate = canMutateBooks(user);
  const [paymentOpen, setPaymentOpen] = useState(false);
  const [payment, setPayment] = useState({ amount: "", paidOn: localIsoDate(), reference: "" });
  const [paymentMethod, setPaymentMethod] = useState<PaymentMethod>("eft");
  const paymentText = textFields(payment, (patch) => setPayment((draft) => ({ ...draft, ...patch })));
  const [creditOpen, setCreditOpen] = useState(false);
  const [creditReason, setCreditReason] = useState("");
  const [lastPayment, setLastPayment] = useState<Payment | null>(null);
  // null until typed in, so a refresh never replaces what someone is writing.
  const [noteDraft, setNoteDraft] = useState<string | null>(null);
  const note = useDocumentAction(setError);
  const colleague = useDocumentAction(setError);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const [actionHandled, setActionHandled] = useState(false);
  const noteText = noteDraft ?? invoice.note_internal ?? "";

  useEffect(() => {
    // Opens on the current balance, not on one kept from an earlier visit.
    if (actionHandled || !current || invoice.is_archive || !canMutate) return;
    // Once, after the page has painted: the dialog then opens as it does from its button.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setActionHandled(true);
    if (requestedAction === "pay" && Number(invoice.balance) > 0) {
      setPayment({ amount: invoice.balance, paidOn: localIsoDate(), reference: "" });
      setPaymentOpen(true);
    } else if (requestedAction === "credit" && !creditNote) {
      setCreditOpen(true);
    }
  }, [actionHandled, canMutate, creditNote, current, invoice, requestedAction]);

  async function handleRecordPayment() {
    if (!canMutate || !current || invoice.is_archive) return;
    const validationError = partialPaymentError({
      amount: payment.amount,
      balance: invoice.balance,
      documentNumber: invoice.invoice_number,
    });
    if (validationError) {
      setError(validationError);
      return;
    }
    await run("Failed to record payment.", async () => {
      const recorded = await createPayment({
        direction: "in",
        invoice_id: invoice.id,
        amount: normalizeMoneyInput(payment.amount) ?? payment.amount.trim(),
        currency: "ZAR",
        paid_on: payment.paidOn,
        tender: paymentMethod,
        reference: payment.reference.trim() || undefined,
      });
      setLastPayment(recorded);
      setPaymentOpen(false);
      setSuccess(`Payment ${recorded.payment_number} recorded.`);
      await refresh();
    });
  }

  async function handleArchive(archived: boolean) {
    if (!current) return;
    setArchiveOpen(false);
    await run("Failed to change the invoice.", async () => {
      const saved = await invoiceAction(invoice.id, archived ? "archive" : "restore");
      save((data) => data && { ...data, invoice: saved });
      setSuccess(
        archived
          ? `${saved.invoice_number} archived. It still counts in the books, VAT and reports.`
          : `${saved.invoice_number} restored to the active list.`,
      );
    });
  }

  async function handleSalesColleague(staffId: string) {
    if (!current) return;
    await colleague.run("Failed to change the sales colleague.", async () => {
      const saved = await updateInvoiceSalesStaff(invoice.id, staffId || null);
      save((data) => data && { ...data, invoice: saved });
      setSuccess(
        saved.sales_staff_name
          ? `Commission on ${saved.invoice_number} now goes to ${saved.sales_staff_name}.`
          : `${saved.invoice_number} no longer has a sales colleague.`,
      );
    });
  }

  async function handleSaveNote() {
    if (!current) return;
    await note.run("Failed to save the internal note.", async () => {
      const saved = await updateInvoiceNote(invoice.id, noteText.trim());
      save((data) => data && { ...data, invoice: saved });
      setNoteDraft(null);
      setSuccess("Internal note saved.");
    });
  }

  async function handleIssueCreditNote() {
    if (!canMutate || !current || creditNote || invoice.is_archive) return;
    await run("Failed to issue credit note.", async () => {
      const created = await createCreditNote({
        invoice_id: invoice.id,
        reason: creditReason.trim() || undefined,
      });
      setCreditOpen(false);
      setCreditReason("");
      setSuccess(`Credit note ${created.credit_note_number} issued.`);
      await refresh();
    });
  }

  if (!visible) return null;

  const showPayment = !invoice.is_archive && canMutate && Number(invoice.balance) > 0;
  const showCreditNote = !invoice.is_archive && canMutate && !creditNote;
  const balance = invoiceBalance(invoice.balance);
  const formatInvoiceAmount = invoice.is_archive ? formatArchiveCurrency : formatZarAmount;
  const vatLabel = invoice.is_archive ? "VAT" : `VAT (${vatPercentLabel(invoice.vat_rate)})`;
  const canEditNote = !invoice.is_archive && canMutate;
  const noteChanged = noteText.trim() !== (invoice.note_internal ?? "");

  return (
    <>
      {invoice.is_archived ? (
        <DocumentNotice
          kind="info"
          title="Archived"
          subtitle="Hidden from the default list. It still counts in the books, VAT and reports."
        />
      ) : null}

      {invoice.is_archive ? <ImportedHistoryNotice document="invoice" /> : null}

      {messages}

      {!invoice.is_archive ? <Stack gap={4} orientation="horizontal">
        <Button
          kind="secondary"
          disabled={busy}
          onClick={() => void run("Failed to download tax invoice.", () => downloadInvoicePdf(invoice.id, invoice.invoice_number))}
        >
          Download tax invoice
        </Button>
        {showPayment ? (
          <Button
            disabled={busy || !current}
            onClick={() => {
              setError(null);
              setPayment({ amount: invoice.balance, paidOn: localIsoDate(), reference: "" });
              setPaymentOpen(true);
            }}
          >
            Record payment in
          </Button>
        ) : null}
        {showCreditNote ? (
          <Button kind="tertiary" disabled={busy || !current} onClick={() => { setError(null); setCreditOpen(true); }}>
            Issue credit note
          </Button>
        ) : null}
        {canMutate ? (
          <OverflowMenu aria-label="More invoice actions" iconDescription="More invoice actions" flipped size="lg">
            {invoice.is_archived ? (
              <OverflowMenuItem itemText="Restore" disabled={!current || busy} onClick={() => void handleArchive(false)} />
            ) : (
              <OverflowMenuItem itemText="Archive" disabled={!current || busy} onClick={() => { setError(null); setArchiveOpen(true); }} />
            )}
          </OverflowMenu>
        ) : null}
      </Stack> : null}

      <ArchiveInvoiceModal
        invoiceNumber={archiveOpen && current ? invoice.invoice_number : null}
        onClose={() => setArchiveOpen(false)}
        onConfirm={() => void handleArchive(true)}
      />

      {!invoice.is_archive && creditNote ? (
        <Stack gap={3}>
          <DocumentNotice
            kind="info"
            title="Credit note"
            subtitle={`${creditNote.credit_note_number} issued on ${formatDate(creditNote.issue_date)}.`}
          />
          <div>
            <Button kind="ghost" size="sm" onClick={() => router.push("/credit-notes")}>
              View credit notes
            </Button>
          </div>
        </Stack>
      ) : null}

      <section className="firstout-tax-invoice">
        <div className="firstout-tax-invoice__header">
          <div>
            <p className="cds--type-productive-heading-03">{invoice.is_archive ? "Imported invoice history" : "Tax invoice"}</p>
            <p className="cds--type-body-01">{invoice.invoice_number}</p>
            <p className="cds--type-body-01">Issue date: {formatDate(invoice.issue_date)}</p>
            {!invoice.is_archive && invoice.due_date ? (
              <p className="cds--type-body-01">Due date: {formatDate(invoice.due_date)}</p>
            ) : null}
          </div>
        </div>
        <div className="firstout-tax-invoice__parties">
          {!invoice.is_archive ? <div>
            <p className="cds--type-label-01">Seller</p>
            {companySettings?.has_logo ? (
              <StaffImage className="firstout-company-logo" src={settingsLogoUrl()} alt="" />
            ) : null}
            <p className="cds--type-body-01">{companySettings?.legal_name ?? "—"}</p>
            <p className="cds--type-body-01">{companySettings?.address ?? "—"}</p>
            <p className="cds--type-body-01">
              VAT {companySettings?.vat_number ?? "—"}
            </p>
          </div> : null}
          <div>
            <p className="cds--type-label-01">Buyer</p>
            <p className="cds--type-body-01">{invoice.customer_name}</p>
            {customer?.billing_address ? (
              <p className="cds--type-body-01">{customer.billing_address}</p>
            ) : null}
            {customer?.vat_number ? (
              <p className="cds--type-body-01">VAT {customer.vat_number}</p>
            ) : null}
            {customer?.email ? <p className="cds--type-body-01">{customer.email}</p> : null}
          </div>
        </div>
        <DocumentTable
          title="Line items"
          rows={invoice.lines}
          rowKey={(line) => line.id}
          columns={[
            {
              header: "Description",
              cell: (line) => (
                <>
                  {line.description}
                  {!invoice.is_archive && line.price_warning ? (
                    <div className="firstout-muted-text">{line.price_warning}</div>
                  ) : null}
                  {!invoice.is_archive && line.suspect_price_warning ? (
                    <div className="firstout-price-warning">{line.suspect_price_warning}</div>
                  ) : null}
                </>
              ),
            },
            { header: "Qty", cell: (line) => line.qty },
            !invoice.is_archive && {
              header: invoice.prices_include_vat ? "Unit incl. VAT" : "Unit excl. VAT",
              cell: (line) => formatZarAmount(invoice.prices_include_vat ? line.unit_inc_vat : line.unit_ex_vat),
            },
            !invoice.is_archive && { header: "Discount", cell: (line) => formatDiscount(line.discount_percent) },
            { header: "Ex VAT", cell: (line) => formatInvoiceAmount(line.ex_vat) },
            { header: vatLabel, cell: (line) => formatInvoiceAmount(line.vat_amount) },
            { header: "Inc VAT", cell: (line) => formatInvoiceAmount(line.inc_vat) },
          ]}
        />
        <div className="firstout-tax-invoice__totals">
          <p className="cds--type-body-01">
            Subtotal ex VAT: {formatInvoiceAmount(invoice.subtotal_ex_vat)}
          </p>
          <p className="cds--type-body-01">
            {vatLabel}: {formatInvoiceAmount(invoice.vat_amount)}
          </p>
          <p className="cds--type-productive-heading-02">
            Total: {formatInvoiceAmount(invoice.total_inc_vat)}
          </p>
          <p className="cds--type-body-01">Paid: {formatSettlementAmount(invoice.amount_paid, invoice.is_archive)}</p>
          {!invoice.is_archive && Number(invoice.amount_credited) > 0 ? (
            <p className="cds--type-body-01">
              Credited: {formatZarAmount(invoice.amount_credited)}
              {creditNote ? <> (<Link href="/credit-notes">{creditNote.credit_note_number}</Link>)</> : null}
            </p>
          ) : null}
          <p className="cds--type-body-01">
            {invoice.is_archive
              ? `Balance owing: ${formatSettlementAmount(invoice.balance, true)}`
              : `${balance.label}: ${balance.amount}`}
          </p>
        </div>
        {invoice.note_printed ? (
          <div>
            <p className="cds--type-label-01">Note</p>
            <p className="cds--type-body-01" style={{ whiteSpace: "pre-wrap" }}>{invoice.note_printed}</p>
          </div>
        ) : null}
      </section>

      {canEditNote && colleagues ? (
        <div style={{ maxWidth: "20rem" }}>
          <Select
            id="invoice-sales-colleague"
            labelText="Sales colleague"
            helperText="Who made this sale. Their commission counts it."
            value={invoice.sales_staff_id ?? ""}
            disabled={!current || colleague.busy}
            onChange={(event) => void handleSalesColleague(event.target.value)}
          >
            <SelectItem value="" text="No colleague (unattributed)" />
            {invoice.sales_staff_id && !colleagues.some((item) => item.id === invoice.sales_staff_id) ? (
              <SelectItem value={invoice.sales_staff_id} text={`${invoice.sales_staff_name ?? "Colleague"} (inactive)`} />
            ) : null}
            {colleagues.map((item) => <SelectItem key={item.id} value={item.id} text={item.name} />)}
          </Select>
        </div>
      ) : invoice.sales_staff_name ? (
        <div>
          <p className="cds--type-label-01">Sales colleague</p>
          <p className="cds--type-body-01">{invoice.sales_staff_name}</p>
        </div>
      ) : null}

      {canEditNote ? (
        <Stack gap={3}>
          <TextArea
            id="invoice-note-internal"
            labelText="Internal note"
            helperText="Staff only. Never printed."
            rows={3}
            maxCount={INVOICE_NOTE_MAX}
            enableCounter
            value={noteText}
            onChange={(event) => setNoteDraft(event.target.value)}
          />
          {noteChanged ? (
            <Stack gap={3} orientation="horizontal">
              <Button size="sm" disabled={!current || note.busy} onClick={() => void handleSaveNote()}>
                {note.busy ? "Saving…" : "Save note"}
              </Button>
              <Button
                size="sm"
                kind="ghost"
                disabled={note.busy}
                onClick={() => setNoteDraft(null)}
              >
                Cancel
              </Button>
            </Stack>
          ) : null}
        </Stack>
      ) : invoice.note_internal ? (
        <div>
          <p className="cds--type-label-01">Internal note</p>
          <p className="cds--type-body-01" style={{ whiteSpace: "pre-wrap" }}>{invoice.note_internal}</p>
          <p className="cds--type-helper-text-01">Staff only. Never printed.</p>
        </div>
      ) : null}

      {invoice.is_archive ? <p className="cds--type-body-01">Payments: Not imported</p> : (
        <DocumentTable
          title="Payments"
          description="Money received against this invoice"
          rows={payments}
          rowKey={(row) => row.id}
          empty="No payments recorded yet."
          columns={[
            { header: "Number", cell: (row) => row.payment_number },
            { header: "Paid on", cell: (row) => formatDate(row.paid_on) },
            { header: "Amount", cell: (row) => formatZarAmount(row.amount) },
            { header: "Method", cell: (row) => paymentMethodLabel(row.tender) },
            { header: "Reference", cell: (row) => row.reference ?? "—" },
            { header: "Reconciled", cell: (row) => (row.is_voided ? "Voided" : row.is_reconciled ? "Yes" : "No") },
          ]}
        />
      )}

      <BooksHistory documentType="invoice" documentId={invoice.id} />

      {!invoice.is_archive ? <Modal
        open={paymentOpen && showPayment}
        modalHeading="Record payment in"
        primaryButtonText={busy ? "Recording…" : "Record payment"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || busy || !payment.amount.trim() || !payment.paidOn}
        onRequestClose={() => setPaymentOpen(false)}
        onRequestSubmit={() => void handleRecordPayment()}
      >
        <Stack gap={5}>
          <TextInput
            id="payment-amount"
            inputMode="decimal"
            labelText="Amount (ZAR)"
            helperText={`Any amount up to the ${formatZarAmount(invoice.balance)} still owing. A smaller amount leaves the invoice partially paid.`}
            {...paymentText("amount")}
            required
          />
          <TextInput
            id="payment-date"
            labelText="Paid on"
            type="date"
            {...paymentText("paidOn")}
            required
          />
          <PaymentMethodFields
            idPrefix="invoice-payment"
            method={paymentMethod}
            reference={payment.reference}
            onMethodChange={setPaymentMethod}
            onReferenceChange={(reference) => setPayment((draft) => ({ ...draft, reference }))}
          />
        </Stack>
      </Modal> : null}

      {!invoice.is_archive ? <Modal
        open={creditOpen && !creditNote}
        modalHeading="Issue credit note"
        primaryButtonText={busy ? "Issuing…" : "Issue credit note"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || busy}
        onRequestClose={() => setCreditOpen(false)}
        onRequestSubmit={() => void handleIssueCreditNote()}
      >
        <TextArea
          id="credit-reason"
          labelText="Reason (optional)"
          value={creditReason}
          onChange={(event) => setCreditReason(event.target.value)}
          rows={3}
        />
      </Modal> : null}

      {!invoice.is_archive && lastPayment ? (
        <DocumentNotice
          kind="info"
          title="Last payment"
          subtitle={`${lastPayment.payment_number} — ${formatZarAmount(lastPayment.amount_zar)} on ${formatDate(lastPayment.paid_on)}.`}
        />
      ) : null}
    </>
  );
}
