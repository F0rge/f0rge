"use client";

import { formatCurrencyAmount } from "@/lib/money";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import Link from "next/link";
import { LoadingTableRows } from "@/components/page-loading";
import {
  Button,
  FileUploaderDropContainer,
  Modal,
  SkeletonText,
  Stack,
  Tag,
  TableContainer,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "next/navigation";
import { useState } from "react";

import { BillPaymentModal } from "@/components/bill-payment-modal";
import { BooksHistory } from "@/components/books-history";
import {
  BackButton,
  createDocumentPage,
  DocumentLoading,
  DocumentTitle,
  type DocumentPageProps,
} from "@/components/document-page/document-page";
import { DocumentNotice, DocumentTable, ImportedHistoryNotice, plural } from "@/components/document-page/document-parts";
import { paymentMethodLabel } from "@/components/payment-method-fields";
import {
  billAction,
  canMutateBooks,
  deleteBillAttachment,
  discardDraftBill,
  downloadBillAttachment,
  formatFxGainLoss,
  formatZarAmount,
  getBill,
  getPurchaseOrder,
  listBooksPeriods,
  listPayments,
  updateBill,
  uploadBillAttachment,
  type AuthUser,
  type Bill,
  type BillAttachment,
} from "@/lib/api";
import { formatSettlementAmount } from "@/lib/source-history";
import { BILL_STATUS } from "@/lib/payment-status";
import { formatDate, localIsoDate } from "@/lib/dates";

function dueNote(bill: Bill): string | null {
  if (!bill.due_date || !["unpaid", "partially_paid", "overdue"].includes(bill.status)) return null;
  const days = Math.round(
    (Date.parse(`${bill.due_date}T00:00:00Z`) - Date.parse(`${localIsoDate()}T00:00:00Z`)) /
      86_400_000,
  );
  if (days < 0) return `Overdue by ${plural(-days, "day")}`;
  return days === 0 ? "Due today" : `Due in ${plural(days, "day")}`;
}

const back = { href: "/bills", label: "Back to bills" };

async function loadBill(id: string) {
  const bill = await getBill(id);
  const payments = bill.is_archive ? [] : (await listPayments({ bill_id: bill.id, limit: 100 })).items;
  return { bill, payments };
}

export default createDocumentPage({
  queryKey: (id) => ["bills", "detail", id],
  load: loadBill,
  loadFailure: "Failed to load bill.",
  refreshes: [["bills"], ["bill-summary"], ["books-events"]],
  Loading: BillLoading,
  Missing: ({ error }) => <DocumentNotice kind="error" title="Not found" subtitle={error ?? "Bill could not be loaded."} />,
  Page: BillDetail,
});

function BillLoading({ user }: { user: AuthUser | null }) {
  return (
    <Stack gap={6}>
      <div style={{ alignSelf: "flex-start" }}><BackButton {...back} /></div>
      <DocumentLoading label="Loading bill…" actionWidths={canMutateBooks(user) ? ["10rem", "10rem"] : ["10rem"]}>
        <div className="firstout-bill-summary">
          {["Total", "FX to ZAR", "Total ZAR", "Paid", "Balance owing", "Issue date", "Due date"].map((label) => (
            <Stack key={label} gap={2} orientation="horizontal">
              <span className="cds--type-body-01">{label}:</span>
              <SkeletonText width="5rem" />
            </Stack>
          ))}
        </div>
        <TableContainer title="Payments" description="Money paid against this bill">
          <LoadingTableRows columns={["Number", "Paid on", "Amount", "ZAR"]} rows={2} />
        </TableContainer>
        <TableContainer title="Lines" description="Bill line items">
          <LoadingTableRows columns={["Description", "Qty", "Unit", "Amount"]} />
        </TableContainer>
      </DocumentLoading>
    </Stack>
  );
}

function BillDetail({
  data: { bill, payments }, visible, user, current, latest, busy, run, refresh, save, setError, setSuccess, messages,
}: DocumentPageProps<Awaited<ReturnType<typeof loadBill>>>) {
  const router = useRouter();
  const canMutate = canMutateBooks(user);
  // Approval posts on the issue date, which a locked books period refuses.
  const unposted = !bill.is_archive && bill.approval_status !== "approved";
  const order = useQuery({
    queryKey: ["purchase-orders", "detail", bill.purchase_order_id],
    queryFn: () => getPurchaseOrder(bill.purchase_order_id!),
    enabled: visible && Boolean(bill.purchase_order_id),
  });
  const periods = useQuery({ queryKey: ["books-periods"], queryFn: listBooksPeriods, enabled: visible && unposted });
  const lockedPeriod = unposted
    ? periods.data?.find(
        (period) =>
          period.status === "locked" && period.period_from <= bill.issue_date && bill.issue_date <= period.period_to,
      )
    : undefined;
  const { confirm, confirmation } = useActionConfirmation();
  const [paying, setPaying] = useState(false);
  const [removing, setRemoving] = useState<BillAttachment | null>(null);
  // null until edited, so a refresh never replaces what someone is typing.
  const [dueDateDraft, setDueDate] = useState<string | null>(null);
  const [notesDraft, setNotes] = useState<string | null>(null);
  const dueDate = dueDateDraft ?? bill.due_date ?? "";
  const notes = notesDraft ?? bill.notes ?? "";

  /** True when the action worked; without `failure`, a confirmation dialog shows the error. */
  async function change(action: () => Promise<Bill>, message: string, failure: string | null = null) {
    if (!current) return false;
    return run(failure, async () => {
      const saved = await action();
      save((data) => data && { ...data, bill: saved });
      setSuccess(message);
    });
  }

  function assertCurrent() {
    if (latest()?.bill.updated_at !== bill.updated_at) {
      throw new Error("The bill is no longer current. Wait for it to reload and review it before continuing.");
    }
  }

  async function changeConfirmed(action: () => Promise<Bill>, message: string) {
    assertCurrent();
    await change(action, message);
  }

  async function upload(files: File[]) {
    for (const file of files) {
      await change(() => uploadBillAttachment(bill.id, file), `${file.name} attached.`, `Failed to upload ${file.name}.`);
    }
  }

  async function download(attachment: BillAttachment) {
    setError(null);
    try {
      await downloadBillAttachment(bill.id, attachment);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download attachment.");
    }
  }

  if (!visible) return null;

  const imported = bill.is_archive;
  const editable = canMutate && !imported && !bill.is_archived;
  const approved = bill.approval_status === "approved";
  const payable = editable && approved && Number(bill.balance_foreign) > 0;
  const voided = bill.status === "void";
  // Archiving an owing bill would hide a debt that stays in Accounts payable.
  const archivable = bill.is_archived ? !voided : !(approved && Number(bill.balance_foreign) > 0);
  const voidable = editable && approved && Number(bill.amount_paid_foreign) === 0;
  const status = BILL_STATUS[bill.status];
  const due = dueNote(bill);
  const vatCents = bill.lines.reduce((sum, line) => sum + Math.round(Number(line.amount_vat) * 100), 0);
  const vatTotal = vatCents / 100;
  const detailsChanged = dueDate !== (bill.due_date ?? "") || notes.trim() !== (bill.notes ?? "");

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <BackButton {...back} />
        <DocumentTitle
          number={bill.bill_number}
          party={<>{bill.supplier_name}{bill.supplier_ref ? ` · Ref ${bill.supplier_ref}` : ""}</>}
        >
          <Tag type={status.tag} size="sm">{status.label}</Tag>
          {bill.is_archived ? <Tag type="gray" size="sm">Archived</Tag> : null}
        </DocumentTitle>
      </div>

      {canMutate && !imported ? (
        <div style={{ display: "flex", flexWrap: "wrap", gap: "0.75rem" }}>
          {editable && !approved ? (
            <Button
              disabled={busy || !current}
              onClick={(event) => confirm(event.currentTarget, {
                heading: "Approve bill?",
                description: `Post ${bill.bill_number} to the ledger and make it available for payment.`,
                primaryText: "Approve bill",
                onSubmit: () => changeConfirmed(() => billAction(bill.id, "approve"), "Bill approved and posted. It's ready to pay."),
              })}
            >
              Approve
            </Button>
          ) : null}
          {editable && bill.approval_status === "draft" ? (
            <Button
              kind="secondary"
              disabled={busy || !current}
              onClick={() =>
                void change(() => billAction(bill.id, "submit"), "Bill submitted for approval.", "Failed to submit bill.")
              }
            >
              Submit for approval
            </Button>
          ) : null}
          {editable && !approved ? (
            <Button as={Link} kind="tertiary" href={`/bills/new?edit=${bill.id}`}>
              Edit
            </Button>
          ) : null}
          {payable ? (
            <Button disabled={busy || !current} onClick={() => { setError(null); setPaying(true); }}>
              Record payment
            </Button>
          ) : null}
          <Button as={Link} kind="tertiary" href={`/bills/new?from=${bill.id}`}>
            Duplicate
          </Button>
          {voidable ? (
            <Button
              kind="danger--ghost"
              disabled={busy || !current}
              onClick={(event) => confirm(event.currentTarget, {
                heading: "Void bill?",
                description: `Reverse ${bill.bill_number} in the books on its issue date, ${formatDate(bill.issue_date)}. It leaves Owing and can't be paid. This cannot be undone.`,
                primaryText: "Void bill",
                danger: true,
                onSubmit: () => changeConfirmed(() => billAction(bill.id, "void"), "Bill voided. Its posting is reversed."),
              })}
            >
              Void bill
            </Button>
          ) : null}
          {archivable ? (
            <Button
              kind="ghost"
              disabled={busy || !current}
              onClick={(event) => {
                if (bill.is_archived) {
                  void change(() => billAction(bill.id, "restore"), "Bill restored.", "Failed to restore bill.");
                  return;
                }
                confirm(event.currentTarget, {
                  heading: "Archive bill?",
                  description: `Move ${bill.bill_number} to Archived. Any ledger entries already posted for this bill stay in the books.`,
                  primaryText: "Archive bill",
                  onSubmit: () => changeConfirmed(() => billAction(bill.id, "archive"), "Bill archived. Find it under Archived."),
                });
              }}
            >
              {bill.is_archived ? "Restore" : "Archive"}
            </Button>
          ) : null}
          {!approved ? (
            <Button
              kind="danger--ghost"
              disabled={busy || !current}
              onClick={(event) => confirm(event.currentTarget, {
                heading: "Discard draft?",
                description: `Delete ${bill.bill_number} and its files. It was never approved, so nothing is in the books. This cannot be undone.`,
                primaryText: "Discard draft",
                danger: true,
                onSubmit: async () => {
                  assertCurrent();
                  await discardDraftBill(bill.id);
                  void refresh();
                  router.push("/bills");
                },
              })}
            >
              Discard draft
            </Button>
          ) : null}
        </div>
      ) : null}

      {imported ? <ImportedHistoryNotice document="bill" /> : null}
      {voided ? (
        <DocumentNotice
          kind="info"
          title="This bill is void."
          subtitle={`Its posting was reversed${bill.voided_at ? ` on ${formatDate(bill.voided_at)}` : ""}. It stays archived and can't be paid.`}
        />
      ) : bill.is_archived ? (
        <DocumentNotice
          kind="info"
          title="This bill is archived."
          subtitle="It's hidden from the active list and the totals. Restore it to change or pay it."
        />
      ) : null}
      {lockedPeriod && !bill.is_archived ? (
        <DocumentNotice
          kind="warning"
          title="This bill can't be approved on its issue date."
          subtitle={`The books from ${formatDate(lockedPeriod.period_from)} to ${formatDate(lockedPeriod.period_to)} are locked. Change the issue date to an open period, then approve it.`}
        >
          {editable ? <Link href={`/bills/new?edit=${bill.id}`}> Edit bill</Link> : null}
        </DocumentNotice>
      ) : !imported && !approved && !bill.is_archived ? (
        <DocumentNotice
          kind="info"
          title={bill.approval_status === "draft" ? "Draft." : "Waiting for approval."}
          subtitle="Approve this bill before you record a payment against it. Approving posts it to the ledger."
        />
      ) : null}
      {messages}

      <div className="firstout-bill-summary">
        {vatTotal ? (
          <>
            <p className="cds--type-body-01">Net: {formatCurrencyAmount((Math.round(Number(bill.amount_foreign) * 100) - vatCents) / 100, bill.currency)}</p>
            <p className="cds--type-body-01">VAT: {formatCurrencyAmount(vatTotal, bill.currency)}</p>
          </>
        ) : null}
        <p className="cds--type-body-01">
          Total: {formatCurrencyAmount(bill.amount_foreign, bill.currency)}
        </p>
        <p className="cds--type-body-01">FX to ZAR: {bill.fx_rate_known ? bill.fx_to_zar : "Not provided in source"}</p>
        <p className="cds--type-body-01">Total ZAR: {bill.fx_rate_known ? formatZarAmount(bill.amount_zar) : "Not provided in source"}</p>
        <p className="cds--type-body-01">Paid ZAR: {formatSettlementAmount(bill.amount_paid_zar, imported)}</p>
        <p className="cds--type-body-01">
          Balance owing:{" "}
          {formatSettlementAmount(bill.balance_foreign, imported, (value) => formatCurrencyAmount(value, bill.currency))}
          {bill.currency !== "ZAR" && !imported ? ` · ${formatZarAmount(bill.balance_zar)}` : ""}
        </p>
        {bill.purchase_order_id ? (
          <p className="cds--type-body-01">
            Purchase order:{" "}
            <Link href={`/purchase-orders/${bill.purchase_order_id}`}>{order.data?.po_number ?? "Open order"}</Link>
          </p>
        ) : null}
        <p className="cds--type-body-01">Issue date: {formatDate(bill.issue_date)}</p>
        <p className="cds--type-body-01">
          Due date: {formatDate(bill.due_date)}
          {due ? ` (${due})` : ""}
        </p>
      </div>

      {editable ? (
        <Stack gap={4}>
          <p className="cds--type-productive-heading-02">Due date and notes</p>
          <TextInput
            id="bill-due-date"
            labelText="Due date"
            type="date"
            value={dueDate}
            invalid={!!dueDate && dueDate < bill.issue_date}
            invalidText="The due date can't be before the issue date."
            onChange={(event) => setDueDate(event.target.value)}
          />
          <TextArea
            id="bill-notes"
            labelText="Notes"
            helperText="Staff only."
            rows={3}
            maxLength={4000}
            value={notes}
            onChange={(event) => setNotes(event.target.value)}
          />
          <div>
            <Button
              kind="secondary"
              size="sm"
              disabled={busy || !current || !detailsChanged || !dueDate || dueDate < bill.issue_date}
              onClick={async () => {
                const saved = await change(
                  () => updateBill(bill.id, {
                    ...(dueDateDraft !== null ? { due_date: dueDate } : {}),
                    ...(notesDraft !== null ? { notes: notes.trim() || null } : {}),
                  }),
                  "Bill details saved.",
                  "Failed to save bill details.",
                );
                if (!saved) return;
                setDueDate(null);
                setNotes(null);
              }}
            >
              Save details
            </Button>
          </div>
        </Stack>
      ) : bill.notes ? (
        <p className="cds--type-body-01">Notes: {bill.notes}</p>
      ) : null}

      <DocumentTable
        title="Attachments"
        description="Supplier invoices, delivery notes and other files"
        rows={bill.attachments}
        rowKey={(attachment) => attachment.id}
        empty="No files yet."
        columns={[
          { header: "File", cell: (attachment) => attachment.filename },
          { header: "Added", cell: (attachment) => formatDate(attachment.uploaded_at) },
          {
            cell: (attachment) => (
              <>
                <Button kind="ghost" size="sm" onClick={() => void download(attachment)}>
                  Download
                </Button>
                {editable && !attachment.read_only ? (
                  <Button
                    kind="danger--ghost"
                    size="sm"
                    disabled={busy || !current}
                    onClick={() => { setError(null); setRemoving(attachment); }}
                  >
                    Remove
                  </Button>
                ) : null}
              </>
            ),
          },
        ]}
      />
      {editable ? (
        <FileUploaderDropContainer
          accept={["application/pdf", ".pdf", "image/png", ".png", "image/jpeg", ".jpg", ".jpeg"]}
          labelText={busy ? "Uploading…" : "Add files: drag a PDF or image here, or click to choose"}
          multiple
          disabled={busy || !current}
          onAddFiles={(_, { addedFiles }) => void upload(addedFiles.filter((file) => !file.invalidFileType))}
        />
      ) : null}

      {imported ? (
        <p className="cds--type-body-01">Payments: Not imported</p>
      ) : (
        <DocumentTable
          title="Payments"
          description="Money paid against this bill"
          rows={payments}
          rowKey={(payment) => payment.id}
          empty="No payments recorded yet."
          columns={[
            { header: "Number", cell: (payment) => payment.payment_number },
            { header: "Paid on", cell: (payment) => formatDate(payment.paid_on) },
            { header: "Amount", cell: (payment) => formatCurrencyAmount(payment.amount, payment.currency) },
            { header: "ZAR", cell: (payment) => formatZarAmount(payment.amount_zar) },
            { header: "FX gain/loss", cell: (payment) => formatFxGainLoss(payment.fx_gain_loss_zar) },
            { header: "Method", cell: (payment) => paymentMethodLabel(payment.tender) },
            { header: "Reference", cell: (payment) => payment.reference ?? "—" },
            {
              header: "Status",
              cell: (payment) => (payment.is_voided ? "Voided" : payment.is_reconciled ? "Reconciled" : "Unreconciled"),
            },
          ]}
        />
      )}

      <DocumentTable
        title="Lines"
        description="Bill line items"
        rows={bill.lines}
        rowKey={(line) => line.id}
        columns={[
          { header: "Description", cell: (line) => line.description },
          !imported && { header: "Account", cell: (line) => line.account_code },
          { header: "Qty", cell: (line) => line.qty },
          !imported && { header: "Unit", cell: (line) => formatCurrencyAmount(line.unit_amount, bill.currency) },
          { header: "Amount", cell: (line) => formatCurrencyAmount(line.amount_foreign, bill.currency) },
          !imported && {
            header: "VAT",
            cell: (line) => (line.vat_rate === null ? "No VAT" : formatCurrencyAmount(line.amount_vat, bill.currency)),
          },
        ]}
      />

      <BooksHistory documentType="bill" documentId={bill.id} />

      {paying && payable ? (
        <BillPaymentModal
          bill={bill}
          disabled={!current}
          onClose={() => setPaying(false)}
          onRecorded={(payment) => {
            setPaying(false);
            setSuccess(`Payment ${payment.payment_number} recorded. FX: ${formatFxGainLoss(payment.fx_gain_loss_zar)}.`);
            void refresh();
          }}
        />
      ) : null}

      {removing ? (
        <Modal
          open
          danger
          size="sm"
          modalLabel={bill.bill_number}
          modalHeading={`Remove ${removing.filename}?`}
          primaryButtonText="Remove"
          secondaryButtonText="Cancel"
          primaryButtonDisabled={busy || !current}
          onRequestClose={() => {
            if (!busy) setRemoving(null);
          }}
          onRequestSubmit={() => {
            const attachment = removing;
            setRemoving(null);
            void change(
              () => deleteBillAttachment(bill.id, attachment.id),
              `${attachment.filename} removed.`,
              "Failed to remove attachment.",
            );
          }}
        >
          <p className="cds--type-body-01">The file is deleted from this bill. This cannot be undone.</p>
        </Modal>
      ) : null}
    </Stack>
  );
}
