"use client";

import { formatZarCents, normalizeMoneyInput } from "@/lib/money";
import { ErrorNotice } from "@/components/error-notice";
import {
  Button,
  InlineNotification,
  Modal,
  NumberInput,
  Stack,
  TextInput,
} from "@carbon/react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useMemo, useRef, useState } from "react";

import { GuardedDraftModal } from "@/components/guarded-draft-modal";
import { CustomerPicker } from "@/components/customer-picker";
import {
  canMutateBooks,
  createRepeatingInvoice,
  formatZarAmount,
  listCustomerOptions,
  deleteRepeatingInvoice,
  previewInvoicePrices,
  runRepeatingInvoice,
  updateRepeatingInvoice,
  type CreateRepeatingInvoicePayload,
  type RepeatingInvoice,
} from "@/lib/api";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { queryKeys } from "@/lib/queries";
import { formatDate, localIsoDate } from "@/lib/dates";
import { workspaceIdentity } from "@/lib/record-workspace";
import { RecordWorkspace, RecordDetails, RecordDetail, type RecordWorkspaceAdapter } from "@/components/record-workspace";

type InvoiceLineForm = {
  description: string;
  qty: number | "";
  unit_ex_vat: string;
};

const emptyLine = (): InvoiceLineForm => ({
  description: "",
  qty: 1,
  unit_ex_vat: "",
});

function scheduleFields(schedule?: RepeatingInvoice) {
  const today = localIsoDate();
  return {
    customerId: schedule?.customer_id ?? "",
    name: schedule?.name ?? "",
    dayOfMonth: schedule?.day_of_month ?? Math.min(Number(today.slice(-2)), 28),
    nextDate: schedule?.next_date ?? today,
    endDate: schedule?.end_date ?? "",
    lines: schedule?.lines.map(({ description, qty, unit_ex_vat }) => ({ description, qty, unit_ex_vat })) ?? [emptyLine()],
  };
}

export default function RepeatingInvoicesPage() {
  const { user } = useAuth();
  return <RepeatingInvoicesContent key={workspaceIdentity(user)} />;
}

function RepeatingInvoicesContent() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const [refreshKey, setRefreshKey] = useState(0);
  const [editing, setEditing] = useState<RepeatingInvoice | null>(null);
  const { confirm, confirmation } = useActionConfirmation();
  const scheduleLauncher = useRef<HTMLElement | null>(null);
  const runLauncher = useRef<HTMLElement | null>(null);
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [runTarget, setRunTarget] = useState<RepeatingInvoice | null>(null);
  const allCustomers = useQuery({
    queryKey: [...queryKeys.customers, "options", { archived: "all" }],
    queryFn: () => listCustomerOptions("all"),
    enabled: Boolean(user),
  });
  const customers = useMemo(() => (allCustomers.data ?? []).filter((item) => !item.is_archived), [allCustomers.data]);
  const loadFailure = allCustomers.error;
  const { error, setError } = usePageError(loadFailure, "Failed to load repeating invoices.");
  const [success, setSuccess] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [runningId, setRunningId] = useState<string | null>(null);
  const [customerId, setCustomerId] = useState("");
  const [name, setName] = useState("");
  const [initial, setInitial] = useState(scheduleFields);
  const [dayOfMonth, setDayOfMonth] = useState<number | "">(initial.dayOfMonth);
  const [nextDate, setNextDate] = useState(initial.nextDate);
  const [endDate, setEndDate] = useState("");
  const [lines, setLines] = useState<InvoiceLineForm[]>([emptyLine()]);

  const editedLines = lines.filter((line) => line.description || line.qty !== 1 || line.unit_ex_vat);
  const initialLines = initial.lines.filter((line) => line.description || line.qty !== 1 || line.unit_ex_vat);
  const dirty = customerId !== initial.customerId || name !== initial.name || dayOfMonth !== initial.dayOfMonth ||
    nextDate !== initial.nextDate || endDate !== initial.endDate ||
    JSON.stringify(editedLines) !== JSON.stringify(initialLines);

  const customerNameById = useMemo(() => new Map(allCustomers.data?.map((row) => [row.id, row.name])), [allCustomers.data]);
  const archivedCustomerIds = useMemo(() => new Set(allCustomers.data?.filter((row) => row.is_archived).map((row) => row.id)), [allCustomers.data]);

  const linesValid = lines.every(
    (line) =>
      line.description.trim() &&
      typeof line.qty === "number" &&
      line.qty > 0 &&
      Number(normalizeMoneyInput(line.unit_ex_vat)) > 0,
  );
  const payloadLines = lines.map(
    (line): CreateRepeatingInvoicePayload["lines"][number] => ({
      description: line.description.trim(),
      qty: line.qty as number,
      unit_ex_vat: normalizeMoneyInput(line.unit_ex_vat) ?? line.unit_ex_vat.trim(),
    }),
  );
  // Totals as the books invoice service would price these lines today (Firstout ADR 0001).
  // Keyed on what changes the amounts, so typing a description does not refetch.
  const canPreview = Boolean(customerId) && linesValid;
  const amountLines = payloadLines.map(({ qty, unit_ex_vat }) => ({ description: "Line", qty, unit_ex_vat }));
  const previewQuery = useQuery({
    queryKey: ["repeating-invoice-preview", customerId, amountLines],
    queryFn: ({ signal }) => previewInvoicePrices({ customer_id: customerId, lines: amountLines }, signal),
    enabled: canPreview,
    placeholderData: keepPreviousData,
  });
  const preview = canPreview ? previewQuery.data : undefined;
  const previewStale = previewQuery.isPlaceholderData;
  const formValid =
    Boolean(customerId) &&
    Boolean(nextDate) &&
    typeof dayOfMonth === "number" &&
    dayOfMonth >= 1 &&
    dayOfMonth <= 28 &&
    lines.length >= 1 &&
    linesValid;

  function loadForm(item?: RepeatingInvoice) {
    scheduleLauncher.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setDialogError(null);
    const fields = scheduleFields(item);
    setInitial(fields);
    setCustomerId(fields.customerId);
    setName(fields.name);
    setDayOfMonth(fields.dayOfMonth);
    setNextDate(fields.nextDate);
    setEndDate(fields.endDate);
    setLines(fields.lines);
  }

  function updateLine(index: number, patch: Partial<InvoiceLineForm>) {
    setLines((current) =>
      current.map((line, lineIndex) => (lineIndex === index ? { ...line, ...patch } : line)),
    );
  }

  function addLine() {
    setLines((current) => [...current, emptyLine()]);
  }

  function removeLine(index: number) {
    setLines((current) => (current.length > 1 ? current.filter((_, i) => i !== index) : current));
  }

  async function saveSchedule() {
    if (!formValid || typeof dayOfMonth !== "number" || saving) return;
    setSaving(true);
    setDialogError(null);
    setSuccess(null);
    try {
      const payload = {
        customer_id: customerId,
        name: name.trim() || null,
        day_of_month: dayOfMonth,
        next_date: nextDate,
        end_date: endDate || null,
        lines: payloadLines,
      };
      if (editing) await updateRepeatingInvoice(editing.id, payload);
      else await createRepeatingInvoice(payload);
      setSuccess(editing ? "Schedule updated." : "Schedule created.");
      setEditing(null);
      setCreateOpen(false);
      setRefreshKey((value) => value + 1);
    } catch (err) {
      setDialogError(err instanceof Error ? err.message : "Could not save schedule.");
    } finally {
      setSaving(false);
    }
  }

  async function handleRun(schedule: RepeatingInvoice) {
    setRunningId(schedule.id);
    setDialogError(null);
    setSuccess(null);
    try {
      const result = await runRepeatingInvoice(schedule.id, schedule.next_date);
      setSuccess(`Created ${result.invoice.invoice_number}.`);
      setRunTarget(null);
      setRefreshKey((value) => value + 1);
    } catch (err) {
      setDialogError(err instanceof Error ? err.message : "Failed to run repeating invoice.");
      setRefreshKey((value) => value + 1);
    } finally {
      setRunningId(null);
    }
  }

  function openEdit(item: RepeatingInvoice) {
    loadForm(item);
    setEditing(item);
  }

  function askToDelete(element: HTMLElement, item: RepeatingInvoice) {
    confirm(element, {
      heading: "Delete schedule?",
      description: `Delete ${item.name || "this schedule"} and its invoice lines?`,
      primaryText: "Delete schedule",
      danger: true,
      onSubmit: async () => {
        await deleteRepeatingInvoice(item.id);
        setRefreshKey((value) => value + 1);
        setSuccess("Schedule deleted.");
      },
    });
  }

  return (
    <Stack gap={6}>
      <ErrorNotice error={error} onClose={() => setError(null)} />

      {success ? (
        <InlineNotification
          kind="success"
          title="Done"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
          lowContrast
        />
      ) : null}

      <RecordWorkspace<RepeatingInvoice>
        adapter={{
          resource: "repeating-invoices", title: "Repeating invoices", singular: "schedule", breadcrumb: "Books",
          description: "Review monthly schedules, pause them and create invoices when ready.", defaultSort: "next_date",
          lifecycle: { activeLabel: "Active", archivedLabel: "Paused" },
          columns: [
            { key: "name", label: "Schedule / customer", render: (item) => item.name || "Unnamed schedule" },
            { key: "day_of_month", label: "Day of month", render: (item) => item.day_of_month, numeric: true },
            { key: "next_date", label: "Next invoice", render: (item) => formatDate(item.next_date) },
            { key: "end_date", label: "End date", render: (item) => item.end_date ? `Ends ${formatDate(item.end_date)}` : "—" },
          ],
          filters: [
            { key: "name", label: "Schedule name", type: "text" },
            { key: "customer_name", label: "Customer", type: "text" },
            { key: "day_of_month", label: "Day of month", type: "number" },
            { key: "next_date", label: "Next invoice", type: "date" },
          ],
          bulkFields: [{ key: "day_of_month", label: "Day of month", type: "number" }, { key: "next_date", label: "Next invoice", type: "date" }],
          actions: canMutate ? [{ key: "edit", label: "Edit" }, { key: "pause", label: "Pause" }, { key: "resume", label: "Resume" }] : [],
          getTitle: (item) => item.name || "Unnamed schedule", getSubtitle: (item) => customerNameById.get(item.customer_id) ?? "Customer",
          canEdit: () => canMutate,
        } satisfies RecordWorkspaceAdapter<RepeatingInvoice>}
        refreshKey={refreshKey}
        onCreate={canMutate ? () => { loadForm(); setError(null); setCreateOpen(true); } : undefined}
        createLabel="Create schedule"
        onEdit={canMutate ? openEdit : undefined}
        renderDetails={(item) => <Stack gap={5}>
          <RecordDetails>
            <RecordDetail label="Customer">{customerNameById.get(item.customer_id) ?? item.customer_id}</RecordDetail>
            <RecordDetail label="Status">{item.is_ended ? "Ended" : item.is_active ? "Active" : "Paused"}</RecordDetail>
            <RecordDetail label="Day of month">{item.day_of_month}</RecordDetail>
            <RecordDetail label="Next invoice">{item.is_ended ? "—" : formatDate(item.next_date)}</RecordDetail>
            {item.end_date ? <RecordDetail label="End date">{formatDate(item.end_date)}</RecordDetail> : null}
          </RecordDetails>
          <div><h3 className="cds--type-heading-compact-01">Invoice lines</h3><ul>{item.lines.map((line) => <li key={line.id}>{line.description} × {line.qty} · {formatZarCents(line.unit_ex_vat)} ex VAT</li>)}</ul></div>
          <Stack gap={3} orientation="horizontal">
            {archivedCustomerIds.has(item.customer_id) ? <Button kind="ghost" href={`/customers/${item.customer_id}`}>Open archived customer</Button> :
              canMutate && item.is_active && !item.is_ended ? (
                <Button kind="tertiary" disabled={runningId !== null} onClick={(event) => { runLauncher.current = event.currentTarget; setDialogError(null); setRunTarget(item); }}>Run now</Button>
              ) : null}
            {canMutate && item.has_issued === false ? (
              <Button kind="danger--tertiary" onClick={(event) => askToDelete(event.currentTarget, item)}>Delete schedule</Button>
            ) : null}
          </Stack>
          {canMutate && item.has_issued !== false ? (
            <p>
              {item.has_issued ? "This schedule has issued invoices." : "This schedule predates issue tracking."}
              {" "}You can pause it or set an end date.
            </p>
          ) : null}
        </Stack>}
      />
      <Modal open={runTarget !== null} modalHeading="Run invoice schedule" launcherButtonRef={runLauncher}
        primaryButtonText={runningId ? "Creating invoice…" : "Create invoice"} secondaryButtonText="Cancel"
        primaryButtonDisabled={runningId !== null}
        onRequestClose={() => { if (!runningId) setRunTarget(null); }}
        onRequestSubmit={() => { if (runTarget) void handleRun(runTarget); }}>
        <Stack gap={4}>
          <ErrorNotice error={dialogError} />
          {runTarget ? (
            <>
              <p>{runTarget.periods_due} {runTarget.periods_due === 1 ? "period is" : "periods are"} due.</p>
              <p>The tax invoice will be dated {formatDate(runTarget.run_issue_date)}. This run creates one invoice and advances the next date.</p>
            </>
          ) : null}
        </Stack>
      </Modal>

      {confirmation}

      <GuardedDraftModal
        open={createOpen || editing !== null}
        dirty={dirty}
        busy={saving}
        launcherButtonRef={scheduleLauncher}
        modalHeading={editing ? "Edit schedule" : "Create repeating invoice"}
        primaryButtonText={saving ? "Saving…" : editing ? "Save changes" : "Create"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={saving || !formValid}
        onRequestClose={() => { setCreateOpen(false); setEditing(null); }}
        onRequestSubmit={() => void saveSchedule()}
        hasScrollingContent
        size="lg"
      >
        <fieldset disabled={saving} style={{ border: 0, padding: 0, margin: 0, minWidth: 0 }}><Stack gap={5}>
          <ErrorNotice error={dialogError} />
          <CustomerPicker
            id="repeating-customer"
            customers={customers}
            selectedId={customerId}
            disabled={saving}
            onChange={setCustomerId}
          />
          <TextInput
            id="repeating-name"
            labelText="Name (optional)"
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
          <NumberInput
            id="repeating-day"
            label="Day of month"
            min={1}
            max={28}
            value={dayOfMonth}
            onChange={(_, { value }) =>
              setDayOfMonth(value === "" ? "" : Number(value))
            }
          />
          <TextInput
            id="repeating-next-date"
            labelText="Next invoice date"
            type="date"
            value={nextDate}
            onChange={(event) => setNextDate(event.target.value)}
            required
          />
          <TextInput id="repeating-end-date" labelText="End date (optional)" type="date"
            value={endDate} onChange={(event) => setEndDate(event.target.value)} />
          <div>
            <p className="cds--label">Lines</p>
            <Stack gap={4}>
              {lines.map((line, index) => (
                <div
                  key={`line-${index}`}
                  style={{
                    display: "grid",
                    gridTemplateColumns: "2fr 1fr 1fr auto",
                    gap: "0.5rem",
                    alignItems: "end",
                  }}
                >
                  <TextInput
                    id={`repeating-line-desc-${index}`}
                    labelText={index === 0 ? "Description" : `Line ${index + 1} description`}
                    hideLabel={index > 0}
                    value={line.description}
                    onChange={(event) => updateLine(index, { description: event.target.value })}
                  />
                  <NumberInput
                    id={`repeating-line-qty-${index}`}
                    label={index === 0 ? "Qty" : `Line ${index + 1} quantity`}
                    hideLabel={index > 0}
                    min={1}
                    value={line.qty}
                    onChange={(_, { value }) =>
                      updateLine(index, { qty: value === "" ? "" : Number(value) })
                    }
                  />
                  <TextInput
                    id={`repeating-line-unit-${index}`}
                    labelText={index === 0 ? "Unit ex VAT" : `Line ${index + 1} unit ex VAT`}
                    hideLabel={index > 0}
                    value={line.unit_ex_vat}
                    onChange={(event) => updateLine(index, { unit_ex_vat: event.target.value })}
                  />
                  {lines.length > 1 ? (
                    <Button kind="ghost" size="sm" onClick={() => removeLine(index)}>
                      Remove
                    </Button>
                  ) : (
                    <span />
                  )}
                </div>
              ))}
            </Stack>
            <Button kind="ghost" size="sm" onClick={addLine} style={{ marginTop: "0.5rem" }}>
              Add line
            </Button>
          </div>
          <div className="firstout-invoice-preview">
            <p className="cds--type-productive-heading-02">Preview</p>
            {preview ? (
              <div style={previewStale ? { opacity: 0.5 } : undefined} aria-busy={previewStale}>
                {previewStale ? <p role="status" className="cds--type-helper-text-01">Updating…</p> : null}
                <p className="cds--type-body-01">Ex VAT: {formatZarAmount(preview.subtotal_ex_vat)}</p>
                <p className="cds--type-body-01">VAT: {formatZarAmount(preview.vat_amount)}</p>
                <p className="cds--type-body-01">
                  <strong>Total inc VAT: {formatZarAmount(preview.total_inc_vat)}</strong>
                </p>
              </div>
            ) : (
              <p role="status" className="cds--type-helper-text-01">
                {!canPreview
                  ? "Choose a customer and complete the lines to see the totals."
                  : previewQuery.isError
                    ? previewQuery.error.message
                    : "Working out the totals…"}
              </p>
            )}
          </div>
        </Stack></fieldset>
      </GuardedDraftModal>
    </Stack>
  );
}
