// Superdesign skipped — implemented Carbon from /vat201 lock/reopen pattern (CLI available).
"use client";

import { calendarIsoDate, formatDate, localIsoDate } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import {
  Button,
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
import { useMemo, useState } from "react";

import {
  can,
  canMutateBooks,
  createBooksPeriod,
  lockBooksPeriod,
  listBooksPeriods,
  reopenBooksPeriod,
  type BooksPeriod,
  type BooksPeriodStatus,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";

const TABLE_HEADERS = [
  { key: "period_from", header: "From" },
  { key: "period_to", header: "To" },
  { key: "status", header: "Status" },
  { key: "actions", header: "" },
] as const;

type PeriodRow = {
  id: string;
  period_from: string;
  period_to: string;
  status: string;
  actions: string;
};

function defaultMonthRange(): { from: string; to: string } {
  const [year, month] = localIsoDate().split("-").map(Number);
  return { from: calendarIsoDate(year, month - 1, 1), to: calendarIsoDate(year, month, 0) };
}

function statusLabel(status: BooksPeriodStatus): string {
  return status === "locked" ? "Locked" : "Open";
}

function statusTagType(status: BooksPeriodStatus): "green" | "gray" {
  return status === "locked" ? "gray" : "green";
}

export default function BooksPeriodsPage() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const canReopen = can(user, "users.manage");
  const [fromDate, setFromDate] = useState(() => defaultMonthRange().from);
  const [toDate, setToDate] = useState(() => defaultMonthRange().to);
  const [saving, setSaving] = useState(false);
  const { confirm, confirmation } = useActionConfirmation();
  const [lockingId, setLockingId] = useState<string | null>(null);
  const [reopenPeriod, setReopenPeriod] = useState<BooksPeriod | null>(null);
  const [reopenReason, setReopenReason] = useState("");
  const [reopening, setReopening] = useState(false);
  const client = useQueryClient();
  const periodsKey = ["books-periods"];
  const periodsQuery = useQuery({
    queryKey: periodsKey,
    queryFn: async () =>
      [...(await listBooksPeriods())].sort((a, b) => a.period_from.localeCompare(b.period_from)),
    enabled: Boolean(user),
  });
  const periods = useMemo(() => periodsQuery.data ?? [], [periodsQuery.data]);
  const current = currentForWrite(periodsQuery);
  const loading = periodsQuery.isPending;
  const { error, setError } = usePageError(periodsQuery.error, "Failed to load books periods.");
  const setPeriods = (update: (current: BooksPeriod[]) => BooksPeriod[]) => {
    client.setQueryData<BooksPeriod[]>(["books-periods"], (current = []) => update(current));
    // Restarts a load still in flight from before this change, which would undo it.
    void client.invalidateQueries({ queryKey: ["books-periods"] });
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
        actions: period.id,
      })),
    [periods],
  );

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
      const created = await createBooksPeriod({
        period_from: periodFrom,
        period_to: periodTo,
      });
      setPeriods((current) => {
        const without = current.filter((period) => period.id !== created.id);
        return [...without, created].sort((a, b) => a.period_from.localeCompare(b.period_from));
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create books period.");
    } finally {
      setSaving(false);
    }
  }

  async function handleLock(period: BooksPeriod) {
    const latest = getCurrentQueryData<BooksPeriod[]>(client, periodsKey)?.find(({ id }) => id === period.id);
    if (!latest || latest.status !== "open" || latest.updated_at !== period.updated_at) {
      throw new Error("The books period is no longer current. Wait for it to reload and review it before locking.");
    }
    setLockingId(period.id);
    setError(null);
    try {
      const locked = await lockBooksPeriod(period.id);
      setPeriods((current) =>
        current.map((entry) => (entry.id === locked.id ? locked : entry)),
      );
    } finally {
      setLockingId(null);
    }
  }

  async function handleReopen() {
    if (!current || !reopenPeriod || !periods.some((p) => p.id === reopenPeriod.id && p.status === "locked") || !reopenReason.trim()) {
      return;
    }
    setReopening(true);
    setError(null);
    try {
      const reopened = await reopenBooksPeriod(reopenPeriod.id, reopenReason);
      setPeriods((current) =>
        current.map((entry) => (entry.id === reopened.id ? reopened : entry)),
      );
      setReopenPeriod(null);
      setReopenReason("");
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to reopen books period.");
    } finally {
      setReopening(false);
    }
  }

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <h1 className="cds--type-productive-heading-04">Books periods</h1>
        <p className="cds--type-body-01">
          Lock accounting periods to block GL posting (invoices, bills, payments, journals, till
          sales, layby complete). Purchase order receipts and transfer dispatches and receipts are also blocked.
        </p>
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      {canMutate ? (
        <Stack gap={4}>
          <Stack gap={4} orientation="horizontal">
            <TextInput
              id="books-period-from"
              type="date"
              labelText="Period from"
              value={fromDate}
              onChange={(event) => setFromDate(event.target.value)}
            />
            <TextInput
              id="books-period-to"
              type="date"
              labelText="Period to"
              value={toDate}
              onChange={(event) => setToDate(event.target.value)}
            />
            <Button
              kind="primary"
              disabled={saving || !canCreate}
              onClick={() => void handleCreate()}
            >
              {saving ? "Creating…" : "Create period"}
            </Button>
          </Stack>
        </Stack>
      ) : null}

      {loading ? (
        <PageLoading
          label="Loading periods…"
          title="Periods"
          columns={TABLE_HEADERS.map(({ header }) => header)}
        />
      ) : periods.length === 0 ? (
        <InlineNotification
          kind="info"
          title="No periods"
          subtitle="Create a date range to manage books period locks."
          hideCloseButton
          lowContrast
        />
      ) : (
        <DataTable rows={rows} headers={[...TABLE_HEADERS]}>
          {({ rows: tableRows, headers, getTableProps, getHeaderProps, getRowProps }) => (
            <TableContainer title="Periods">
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
                    return (
                      <TableRow {...getRowProps({ row })} key={row.id}>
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
                          if (cell.info.header === "actions" && period) {
                            return (
                              <TableCell key={cell.id}>
                                <Stack gap={3} orientation="horizontal">
                                  {canMutate && period.status === "open" ? (
                                    <Button
                                      kind="primary"
                                      size="sm"
                                      disabled={!current || lockingId === period.id}
                                      onClick={(event) => confirm(event.currentTarget, {
                                        heading: "Lock books period?",
                                        description: `Block posting to the ledger, purchase order receipts, and transfer dispatches and receipts dated ${period.period_from} to ${period.period_to}. An administrator can reopen the period.`,
                                        primaryText: "Lock period",
                                        onSubmit: () => handleLock(period),
                                      })}
                                    >
                                      {lockingId === period.id ? "Locking…" : "Lock"}
                                    </Button>
                                  ) : null}
                                  {canReopen && period.status === "locked" ? (
                                    <Button
                                      kind="danger--tertiary"
                                      disabled={!current}
                                      size="sm"
                                      onClick={() => {
                                        setReopenReason("");
                                        setError(null);
                                        setReopenPeriod(period);
                                      }}
                                    >
                                      Reopen
                                    </Button>
                                  ) : null}
                                </Stack>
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

      <Modal
        open={reopenPeriod !== null}
        modalHeading="Reopen period"
        primaryButtonText={reopening ? "Reopening…" : "Reopen"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || reopening || !reopenReason.trim()}
        onRequestClose={() => setReopenPeriod(null)}
        onRequestSubmit={() => void handleReopen()}
      >
        <TextArea
          id="books-period-reopen-reason"
          labelText="Reason"
          value={reopenReason}
          onChange={(event) => setReopenReason(event.target.value)}
          rows={3}
        />
      </Modal>
    </Stack>
  );
}
