"use client";

import { calendarIsoDate, formatDate, localIsoDate } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import {
  Button,
  Checkbox,
  DataTable,
  InlineNotification,
  Modal,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo, useState, type ClipboardEvent } from "react";

import {
  can,
  formatZarAmount,
  canMutateBooks,
  createVat201Period,
  downloadVat201PeriodCsv,
  downloadVat201PeriodPdf,
  getVat201Period,
  listVat201Periods,
  lockVat201Period,
  reopenVat201Period,
  type Vat201Draft,
  type Vat201Period,
  type Vat201PeriodDetail,
  type Vat201PeriodStatus,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";

const TABLE_HEADERS = [
  { key: "period_from", header: "From" },
  { key: "period_to", header: "To" },
  { key: "status", header: "Status" },
] as const;

const WORKSHEET_ROWS = [
  { key: "standard_rated_supplies_ex_vat", label: "Net invoiced sales (excl. VAT)" },
  { key: "output_tax", label: "Output VAT on net invoiced sales" },
  { key: "input_tax", label: "Input VAT in this worksheet" },
  { key: "net_vat_payable", label: "Worksheet VAT balance" },
] as const;

type PeriodRow = {
  id: string;
  period_from: string;
  period_to: string;
  status: string;
};

function defaultBimonthly(): { from: string; to: string } {
  const [year, month] = localIsoDate().split("-").map(Number);
  return { from: calendarIsoDate(year, month - 3, 1), to: calendarIsoDate(year, month - 1, 0) };
}

function statusLabel(status: Vat201PeriodStatus): string {
  if (status === "due") {
    return "Due";
  }
  if (status === "locked") {
    return "Locked";
  }
  return "Draft";
}

function statusTagType(status: Vat201PeriodStatus): "blue" | "red" | "gray" {
  if (status === "due") {
    return "red";
  }
  if (status === "locked") {
    return "gray";
  }
  return "blue";
}

/** Copy the full field as a plain decimal without display formatting. */
function draftAmount(value: string) {
  return {
    value: formatZarAmount(value),
    onCopy(event: ClipboardEvent<HTMLInputElement>) {
      const field = event.currentTarget;
      if (field.selectionStart !== 0 || field.selectionEnd !== field.value.length) return;
      event.clipboardData.setData("text/plain", value);
      event.preventDefault();
    },
  };
}

function DraftWorksheet({ draft }: { draft: Vat201Draft }) {
  return (
    <Stack gap={6}>
      <Stack gap={4} orientation="horizontal">
        <TextInput id="vendor-name" labelText="Vendor name" value={draft.vendor_name} readOnly />
        <TextInput
          id="vendor-vat"
          labelText="VAT number"
          value={draft.vendor_vat_number}
          readOnly
        />
      </Stack>
      <TableContainer title="VAT201 worksheet">
        <Table>
          <TableHead>
            <TableRow>
              <TableHeader>Description</TableHeader>
              <TableHeader>Amount (ZAR)</TableHeader>
            </TableRow>
          </TableHead>
          <TableBody>
            {WORKSHEET_ROWS.map(({ key, label }) => (
              <TableRow key={key}>
                <TableCell>{label}</TableCell>
                <TableCell>
                  <TextInput id={key} labelText={label} hideLabel {...draftAmount(draft[key])} readOnly />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </TableContainer>
      <p className="cds--type-body-01">
        Period: {formatDate(draft.period_from)} to {formatDate(draft.period_to)} — {draft.invoice_count} invoice(s),{" "}
        {draft.credit_note_count} credit note(s).
      </p>
    </Stack>
  );
}

export default function Vat201Page() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const canReopen = can(user, "users.manage");
  const [selected, setSelected] = useState<Vat201PeriodDetail | null>(null);
  const [fromDate, setFromDate] = useState(() => defaultBimonthly().from);
  const [toDate, setToDate] = useState(() => defaultBimonthly().to);
  const [detailLoading, setDetailLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const { confirm, confirmation } = useActionConfirmation();
  const [locking, setLocking] = useState(false);
  const [lockBooks, setLockBooks] = useState(false);
  const [reopenOpen, setReopenOpen] = useState(false);
  const [reopenReason, setReopenReason] = useState("");
  const [reopening, setReopening] = useState(false);
  const client = useQueryClient();
  const periodsKey = ["vat201-periods"];
  const periodsQuery = useQuery({ queryKey: periodsKey, queryFn: listVat201Periods, enabled: Boolean(user) });
  const periods = useMemo(() => periodsQuery.data ?? [], [periodsQuery.data]);
  const loading = periodsQuery.isPending;
  const { error, setError } = usePageError(periodsQuery.error, "Failed to load VAT201 periods.");
  const setPeriods = (update: (current: Vat201Period[]) => Vat201Period[]) => {
    client.setQueryData<Vat201Period[]>(["vat201-periods"], (current = []) => update(current));
    // Restarts a load still in flight from before this change, which would undo it.
    void client.invalidateQueries({ queryKey: ["vat201-periods"] });
  };

  const periodById = useMemo(
    () => Object.fromEntries(periods.map((period) => [period.id, period])),
    [periods],
  );

  const rows: PeriodRow[] = useMemo(
    () =>
      periods.map((period) => ({
        id: period.id,
        period_from: formatDate(period.period_from),
        period_to: formatDate(period.period_to),
        status: statusLabel(period.status),
      })),
    [periods],
  );

  const selectedCurrent = currentForWrite(periodsQuery) && selected != null && periodById[selected.id]?.status === selected.status;

  const selectPeriod = async (id: string) => {
    setDetailLoading(true);
    setError(null);
    try {
      setSelected(await getVat201Period(id));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load VAT201 period.");
    } finally {
      setDetailLoading(false);
    }
  };

  const canCreate = Boolean(fromDate.trim() && toDate.trim());

  async function handleCreate() {
    const periodFrom = fromDate.trim();
    const periodTo = toDate.trim();
    if (!periodFrom || !periodTo) {
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const created = await createVat201Period({
        period_from: periodFrom,
        period_to: periodTo,
      });
      setPeriods((current) => {
        const without = current.filter((period) => period.id !== created.id);
        return [...without, created].sort((a, b) => a.period_from.localeCompare(b.period_from));
      });
      setSelected(created);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create VAT201 period.");
    } finally {
      setSaving(false);
    }
  }

  async function handleLock() {
    const latest = getCurrentQueryData<Vat201Period[]>(client, periodsKey)?.find(({ id }) => id === selected?.id);
    if (!selected || !latest || latest.status === "locked" ||
      latest.status !== selected.status || latest.updated_at !== selected.updated_at) {
      throw new Error("The VAT201 period is no longer current. Wait for it to reload and review it before locking.");
    }
    setLocking(true);
    setError(null);
    try {
      const locked = await lockVat201Period(selected.id, { lock_books: lockBooks });
      setSelected(locked);
      setPeriods((current) =>
        current.map((period) => (period.id === locked.id ? { ...period, ...locked } : period)),
      );
    } finally {
      setLocking(false);
    }
  }

  async function handleReopen() {
    if (!selectedCurrent || !selected || !reopenReason.trim()) {
      return;
    }
    setReopening(true);
    setError(null);
    try {
      const reopened = await reopenVat201Period(selected.id, reopenReason);
      setSelected(reopened);
      setPeriods((current) =>
        current.map((period) =>
          period.id === reopened.id ? { ...period, ...reopened } : period,
        ),
      );
      setReopenOpen(false);
      setReopenReason("");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to reopen VAT201 period.");
    } finally {
      setReopening(false);
    }
  }

  async function handleDownloadCsv() {
    if (!selected) {
      return;
    }
    try {
      await downloadVat201PeriodCsv(selected.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download CSV.");
    }
  }

  async function handleDownloadPdf() {
    if (!selected) {
      return;
    }
    try {
      await downloadVat201PeriodPdf(selected.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download PDF.");
    }
  }

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <h1 className="cds--type-productive-heading-04">VAT201</h1>
        <p className="cds--type-body-01">
          Review VAT totals by bi-monthly period.
        </p>
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      <InlineNotification
        kind="warning"
        title="Worksheet only"
        subtitle="Reconcile these totals before completing your return in SARS eFiling."
        hideCloseButton
        lowContrast
      />

      {canMutate ? (
        <Stack gap={4}>
          <Stack gap={4} orientation="horizontal">
            <TextInput
              id="vat-period-from"
              type="date"
              labelText="Period from"
              value={fromDate}
              onChange={(event) => setFromDate(event.target.value)}
            />
            <TextInput
              id="vat-period-to"
              type="date"
              labelText="Period to"
              value={toDate}
              onChange={(event) => setToDate(event.target.value)}
            />
            <Button kind="primary" disabled={saving || !canCreate} onClick={() => void handleCreate()}>
              {saving ? "Creating…" : "Create period"}
            </Button>
          </Stack>
          <p className="cds--type-helper-text-01">
            Bi-monthly, e.g. 2026-07-01 to 2026-08-31
          </p>
        </Stack>
      ) : null}

      {loading ? (
        <PageLoading
          label="Loading periods…"
          title="Periods"
          description="Select a period to view its VAT201 draft"
          columns={TABLE_HEADERS.map(({ header }) => header)}
        />
      ) : periods.length === 0 ? (
        <InlineNotification
          kind="info"
          title="No periods"
          subtitle="Create a bi-monthly period to load a VAT201 draft."
          hideCloseButton
          lowContrast
        />
      ) : (
        <DataTable rows={rows} headers={[...TABLE_HEADERS]}>
          {({ rows: tableRows, headers, getTableProps, getHeaderProps, getRowProps }) => (
            <TableContainer title="Periods" description="Select a period to view its VAT201 draft">
              <Table {...getTableProps()}>
                <TableHead>
                  <TableRow>
                    {headers.map((header) => (
                      <TableHeader {...getHeaderProps({ header })} key={header.key}>
                        {header.header}
                      </TableHeader>
                    ))}
                  </TableRow>
                </TableHead>
                <TableBody>
                  {tableRows.map((row) => {
                    const period = periodById[row.id];
                    const isSelected = selected?.id === row.id;
                    return (
                      <TableRow
                        {...getRowProps({ row })}
                        key={row.id}
                        onClick={() => {
                          void selectPeriod(row.id);
                        }}
                        style={{ cursor: "pointer", fontWeight: isSelected ? 600 : undefined }}
                      >
                        {row.cells.map((cell) => {
                          if (cell.info.header === "status" && period) {
                            return (
                              <TableCell key={cell.id}>
                                <Tag type={statusTagType(period.status)}>
                                  {statusLabel(period.status)}
                                </Tag>
                              </TableCell>
                            );
                          }
                          return <TableCell key={cell.id}>{cell.value}</TableCell>;
                        })}
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </TableContainer>
          )}
        </DataTable>
      )}

      {detailLoading ? <p className="cds--type-body-01">Loading draft…</p> : null}

      {selected && periodById[selected.id] ? (
        <Stack gap={6}>
          <DraftWorksheet draft={selected.draft} />
          <Stack gap={4} orientation="horizontal">
            <Button kind="secondary" onClick={() => void handleDownloadCsv()}>
              Download CSV
            </Button>
            <Button kind="tertiary" onClick={() => void handleDownloadPdf()}>
              Download PDF
            </Button>
            {canMutate && selected.status !== "locked" ? (
              <>
                <Checkbox
                  id="vat201-lock-books"
                  labelText="Also lock matching books period"
                  checked={lockBooks}
                  onChange={(_, { checked }) => setLockBooks(checked)}
                />
                <Button kind="primary" disabled={!selectedCurrent || locking} onClick={(event) => confirm(event.currentTarget, {
                  heading: "Lock VAT201 period?",
                  description: `Save the VAT201 figures for ${selected.period_from} to ${selected.period_to} as a locked snapshot.${lockBooks ? " This also locks the matching books period." : ""}`,
                  primaryText: "Lock period",
                  onSubmit: handleLock,
                })}>
                  {locking ? "Locking…" : "Lock"}
                </Button>
              </>
            ) : null}
            {canReopen && selected.status === "locked" ? (
              <Button
                kind="danger--tertiary"
                disabled={!selectedCurrent}
                onClick={() => {
                  setReopenReason("");
                  setError(null);
                  setReopenOpen(true);
                }}
              >
                Reopen
              </Button>
            ) : null}
          </Stack>
        </Stack>
      ) : null}

      <Modal
        open={reopenOpen}
        modalHeading="Reopen period"
        primaryButtonText={reopening ? "Reopening…" : "Reopen"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!selectedCurrent || reopening || !reopenReason.trim()}
        onRequestClose={() => setReopenOpen(false)}
        onRequestSubmit={() => void handleReopen()}
      >
        <TextArea
          id="vat201-reopen-reason"
          labelText="Reason"
          value={reopenReason}
          onChange={(event) => setReopenReason(event.target.value)}
          rows={3}
        />
      </Modal>
    </Stack>
  );
}
