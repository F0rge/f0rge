"use client";

import { formatDate } from "@/lib/dates";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { ErrorNotice } from "@/components/error-notice";
import { createWorkspaceTable } from "@/components/record-workspace";
import { ServerSearchComboBox } from "@/components/server-search-combo-box";
import {
  Button,
  InlineNotification,
  Modal,
  Stack,
  TextArea,
} from "@carbon/react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import {
  canMutateBooks,
  createCreditNote,
  downloadCreditNotePdf,
  formatZarAmount,
  listCreditNotes,
  listInvoices,
  type CreditNote,
  type InvoiceListItem,
} from "@/lib/api";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";

const CreditNotesTable = createWorkspaceTable<CreditNote, { download: (note: CreditNote) => void }>({
  id: "credit-notes",
  title: "Credit notes",
  plural: "credit notes",
  singular: "credit note",
  source: { kind: "server", resource: "credit-notes" },
  defaultSort: "-issue_date",
  getRowId: (note) => note.id,
  getRowLabel: (note) => note.credit_note_number,
  searchPlaceholder: "Search by credit note or invoice number",
  empty: { title: "No credit notes", description: "No credit notes have been issued yet." },
  fields: [
    { key: "credit_note_number", label: "Number", type: "text" },
    { key: "invoice_number", label: "Invoice", type: "text" },
    { key: "issue_date", label: "Issue date", type: "date" },
    { key: "reason", label: "Reason", type: "text", nullable: true },
    { key: "subtotal_ex_vat", label: "Ex VAT", type: "number" },
    { key: "vat_amount", label: "VAT", type: "number" },
    { key: "total_inc_vat", label: "Inc VAT", type: "number" },
    { key: "created_at", label: "Created", type: "date" },
    { key: "updated_at", label: "Updated", type: "date" },
  ],
  columns: [
    { key: "credit_note_number", label: "Number", sortable: true, render: (note) => note.credit_note_number },
    { key: "invoice_number", label: "Invoice", sortable: true, render: (note) => note.invoice_number },
    { key: "issue_date", label: "Issue date", sortable: true, render: (note) => formatDate(note.issue_date) },
    { key: "reason", label: "Reason", sortable: true, render: (note) => note.reason?.trim() || "—" },
    { key: "subtotal_ex_vat", label: "Ex VAT", numeric: true, sortable: true, render: (note) => formatZarAmount(note.subtotal_ex_vat) },
    { key: "vat_amount", label: "VAT", numeric: true, sortable: true, render: (note) => formatZarAmount(note.vat_amount) },
    { key: "total_inc_vat", label: "Inc VAT", numeric: true, sortable: true, render: (note) => formatZarAmount(note.total_inc_vat) },
    {
      key: "actions", label: "Action",
      render: (note, { download }) => (
        <Stack gap={3} orientation="horizontal">
          <Button as={Link} kind="ghost" size="sm" href={`/invoices/${note.invoice_id}`}>View invoice</Button>
          <Button kind="ghost" size="sm" onClick={() => download(note)}>Download PDF</Button>
        </Stack>
      ),
    },
  ],
});

type InvoiceOption = {
  id: string;
  label: string;
};

function invoiceToOption(invoice: InvoiceListItem): InvoiceOption {
  return {
    id: invoice.id,
    label: `${invoice.invoice_number} — ${invoice.customer_name}`,
  };
}

export default function CreditNotesPage() {
  const { user } = useAuth();
  const router = useRouter();
  const canMutate = canMutateBooks(user);
  const [refreshKey, setRefreshKey] = useState(0);
  const [createOpen, setCreateOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [invoiceId, setInvoiceId] = useState("");
  const [invoiceQuery, setInvoiceQuery] = useState("");
  const debouncedInvoiceQuery = useDebouncedValue(invoiceQuery);
  const [reason, setReason] = useState("");
  const optionsQuery = useQuery({
    queryKey: ["credit-notes", "invoice-options", debouncedInvoiceQuery],
    queryFn: async () => {
      const page = await listInvoices({ limit: 25, q: debouncedInvoiceQuery || undefined });
      if (!page.items.length) return [];
      const notes = await listCreditNotes({ invoiceIds: page.items.map((invoice) => invoice.id), limit: 100 });
      const credited = new Set(notes.items.map((note) => note.invoice_id));
      return page.items.filter((invoice) => !credited.has(invoice.id)).map(invoiceToOption);
    },
    enabled: createOpen && canMutate,
    placeholderData: keepPreviousData,
  });
  const availableInvoices = optionsQuery.data ?? [];

  const { error, setError } = usePageError(optionsQuery.error, "Failed to load invoices.");

  const formValid = createOpen && canMutate && currentForWrite(optionsQuery) && availableInvoices.some((invoice) => invoice.id === invoiceId);

  function resetCreateForm() {
    setError(null);
    setInvoiceId("");
    setInvoiceQuery("");
    setReason("");
  }

  async function handleCreate() {
    if (!formValid) {
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await createCreditNote({
        invoice_id: invoiceId,
        reason: reason.trim() || undefined,
      });
      setCreateOpen(false);
      resetCreateForm();
      // Reloads the table and, through the "credit-notes" key, the invoice choices.
      setRefreshKey((key) => key + 1);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to issue credit note.");
    } finally {
      setSaving(false);
    }
  }

  async function handleDownload(creditNoteId: string, creditNoteNumber: string) {
    setError(null);
    try {
      await downloadCreditNotePdf(creditNoteId, creditNoteNumber);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download credit note PDF.");
    }
  }


  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Credit notes</h1>
          <p className="cds--type-body-01">
            Reverse VAT and accounts receivable on a tax invoice.
          </p>
        </div>
        {canMutate ? (
          <Button
            onClick={() => {
              resetCreateForm();
              setCreateOpen(true);
            }}
          >
            Issue credit note
          </Button>
        ) : null}
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      <CreditNotesTable
        refreshKey={refreshKey}
        context={{ download: (note) => void handleDownload(note.id, note.credit_note_number) }}
        onRowOpen={(note) => router.push(`/invoices/${note.invoice_id}`)}
      />

      <Modal
        open={createOpen}
        modalHeading="Issue credit note"
        primaryButtonText={saving ? "Issuing…" : "Issue credit note"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={saving || !formValid}
        onRequestClose={() => setCreateOpen(false)}
        onRequestSubmit={() => void handleCreate()}
      >
        <Stack gap={5}>
          {availableInvoices.length === 0 && !invoiceId && !debouncedInvoiceQuery && !optionsQuery.isPending && !optionsQuery.isError ? (
            <InlineNotification
              kind="info"
              title="No invoices available"
              subtitle="Every tax invoice already has a credit note."
              hideCloseButton
              lowContrast
            />
          ) : null}
          {isAccessDenied(optionsQuery.error) ? (
            <Button kind="ghost" size="sm" onClick={() => void optionsQuery.refetch()}>Retry invoice choices</Button>
          ) : <ServerSearchComboBox
            id="credit-note-invoice"
            titleText="Tax invoice"
            placeholder="Search invoice number or customer…"
            items={availableInvoices}
            selectedId={invoiceId}
            onSearch={setInvoiceQuery}
            onSelect={(option) => setInvoiceId(option?.id ?? "")}
            helperText={availableInvoices.length === 0 && debouncedInvoiceQuery && !invoiceId ? "No invoices without a credit note match this search." : undefined}
          />}
          <TextArea
            id="credit-note-reason"
            labelText="Reason (optional)"
            value={reason}
            onChange={(event) => setReason(event.target.value)}
            rows={3}
          />
        </Stack>
      </Modal>
    </Stack>
  );
}
