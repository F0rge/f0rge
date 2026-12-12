"use client";

import { Button, Stack } from "@carbon/react";
import Link from "next/link";
import { createWorkspaceTable } from "@/components/record-workspace";
import { formatZarAmount, type CreditNote } from "@/lib/api";
import { formatDate } from "@/lib/dates";

export const CreditNotesTable = createWorkspaceTable<CreditNote, { download: (note: CreditNote) => void }>({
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
