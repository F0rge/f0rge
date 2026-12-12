"use client";

import { formatZarCents } from "@/lib/money";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading, StaleRows } from "@/components/page-loading";
import {
  Button,
  DataTable,
  FileUploaderDropContainer,
  FileUploaderItem,
  InlineNotification,
  Modal,
  Pagination,
  Select,
  SelectItem,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
  TextInput,
} from "@carbon/react";
import { keepPreviousData, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useEffectEvent, useMemo, useState } from "react";

import { BooksHistory } from "@/components/books-history";
import {
  canMutateBooks,
  commitJournalImport,
  createJournal,
  formatPriceAmount,
  formatZarAmount,
  getJournal,
  listAccounts,
  listJournals,
  parsePriceInput,
  postJournal,
  previewJournalImport,
  roundHalfUp,
  voidJournal,
  type CreateJournalLinePayload,
  type Journal,
  type JournalImportPreview,
  type JournalListItem,
  type JournalStatus,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { formatDate, localIsoDate } from "@/lib/dates";

const TABLE_HEADERS = [
  { key: "entry_date", header: "Date" },
  { key: "journal_number", header: "Number" },
  { key: "narration", header: "Narration" },
  { key: "source", header: "Source" },
  { key: "status", header: "Status" },
  { key: "debit", header: "Debit" },
  { key: "credit", header: "Credit" },
  { key: "actions", header: "" },
] as const;

type JournalRow = {
  id: string;
  entry_date: string;
  journal_number: string;
  narration: string;
  source: string;
  status: string;
  debit: string;
  credit: string;
  actions: string;
};

type JournalLineForm = {
  account_id: string;
  debit_zar: string;
  credit_zar: string;
};

type CreateStatus = "draft" | "posted";

const emptyLine = (): JournalLineForm => ({
  account_id: "",
  debit_zar: "",
  credit_zar: "",
});

function amountValue(raw: string): number {
  const parsed = parsePriceInput(raw);
  if (parsed === null || parsed < 0) {
    return 0;
  }
  return roundHalfUp(parsed, 2);
}

function lineIsXor(line: JournalLineForm): boolean {
  const debit = amountValue(line.debit_zar);
  const credit = amountValue(line.credit_zar);
  return (debit > 0 && credit === 0) || (credit > 0 && debit === 0);
}

function statusLabel(status: JournalStatus): string {
  if (status === "draft") {
    return "Draft";
  }
  if (status === "posted") {
    return "Posted";
  }
  return "Voided";
}

function statusTagType(status: JournalStatus): "blue" | "green" | "gray" {
  if (status === "draft") {
    return "blue";
  }
  if (status === "posted") {
    return "green";
  }
  return "gray";
}

export default function JournalsPage() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const [createOpen, setCreateOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const { confirm, confirmation } = useActionConfirmation();
  const [actionId, setActionId] = useState<string | null>(null);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(10);
  const [entryDate, setEntryDate] = useState(localIsoDate());
  const [memo, setMemo] = useState("");
  const [createStatus, setCreateStatus] = useState<CreateStatus>("posted");
  const [lines, setLines] = useState<JournalLineForm[]>([emptyLine(), emptyLine()]);
  const [viewJournal, setViewJournal] = useState<Journal | null>(null);
  const [voidTarget, setVoidTarget] = useState<JournalListItem | null>(null);
  const [importOpen, setImportOpen] = useState(false);
  const [importFile, setImportFile] = useState<File | null>(null);
  const [importPreview, setImportPreview] = useState<JournalImportPreview | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  const [success, setSuccess] = useState<string | null>(null);

  const client = useQueryClient();
  const journalsKey = ["journals", { page, pageSize }];
  const journalsQuery = useQuery({
    queryKey: journalsKey,
    queryFn: () => listJournals({ limit: pageSize, offset: (page - 1) * pageSize }),
    enabled: Boolean(user),
    placeholderData: keepPreviousData,
  });
  const accountsQuery = useQuery({ queryKey: ["accounts"], queryFn: listAccounts, enabled: createOpen && canMutate });
  const journals = useMemo(() => journalsQuery.data?.items ?? [], [journalsQuery.data]);
  const current = currentForWrite(journalsQuery);
  const total = journalsQuery.data?.total ?? 0;
  const accounts = useMemo(() => accountsQuery.data ?? [], [accountsQuery.data]);
  const loading = journalsQuery.isPending;
  const loadFailure = journalsQuery.error
    ? { error: journalsQuery.error, fallback: "Failed to load journals." }
    : accountsQuery.error ? { error: accountsQuery.error, fallback: "Failed to load accounts." } : null;
  const { error, setError } = usePageError(loadFailure?.error ?? null, loadFailure?.fallback ?? "");
  const loadJournals = () => client.invalidateQueries({ queryKey: ["journals"] });

  const journalById = useMemo(
    () => Object.fromEntries(journals.map((entry) => [entry.id, entry])),
    [journals],
  );

  const activeAccounts = useMemo(
    () => accounts.filter((account) => !account.is_archived),
    [accounts],
  );

  const totals = useMemo(() => {
    const debit = roundHalfUp(
      lines.reduce((sum, line) => sum + amountValue(line.debit_zar), 0),
      2,
    );
    const credit = roundHalfUp(
      lines.reduce((sum, line) => sum + amountValue(line.credit_zar), 0),
      2,
    );
    return { debit, credit };
  }, [lines]);

  const linesValid = lines.every((line) => line.account_id && lineIsXor(line));
  const balanced =
    totals.debit > 0 && formatPriceAmount(totals.debit) === formatPriceAmount(totals.credit);
  const formValid = Boolean(entryDate.trim()) && lines.length >= 2 && linesValid && balanced;

  function resetCreateForm() {
    setEntryDate(localIsoDate());
    setMemo("");
    setCreateStatus("posted");
    setLines([emptyLine(), emptyLine()]);
  }

  function resetImport() {
    setImportFile(null);
    setImportPreview(null);
    setImportError(null);
    setImportBusy(false);
  }

  const importCanCommit =
    importPreview !== null && importPreview.balanced && importPreview.errors.length === 0;

  function updateLine(index: number, patch: Partial<JournalLineForm>) {
    setLines((current) =>
      current.map((line, lineIndex) => {
        if (lineIndex !== index) {
          return line;
        }
        const next = { ...line, ...patch };
        if (patch.debit_zar !== undefined && patch.debit_zar.trim()) {
          next.credit_zar = "";
        }
        if (patch.credit_zar !== undefined && patch.credit_zar.trim()) {
          next.debit_zar = "";
        }
        return next;
      }),
    );
  }

  function addLine() {
    setLines((current) => [...current, emptyLine()]);
  }

  function removeLine(index: number) {
    setLines((current) => (current.length > 2 ? current.filter((_, i) => i !== index) : current));
  }

  async function handleCreate() {
    if (!formValid) {
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await createJournal({
        entry_date: entryDate.trim(),
        memo: memo.trim() || undefined,
        source: "manual",
        status: createStatus,
        lines: lines.map((line): CreateJournalLinePayload => {
          const debit = amountValue(line.debit_zar);
          const credit = amountValue(line.credit_zar);
          return {
            account_id: line.account_id,
            debit_zar: formatPriceAmount(debit),
            credit_zar: formatPriceAmount(credit),
          };
        }),
      });
      setCreateOpen(false);
      resetCreateForm();
      await loadJournals();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create journal.");
    } finally {
      setSaving(false);
    }
  }

  async function handlePost(journalId: string) {
    const latest = getCurrentQueryData<typeof journalsQuery.data>(client, journalsKey)?.items.find(({ id }) => id === journalId);
    if (latest?.status !== "draft") {
      throw new Error("The journal is no longer current. Wait for it to reload and review it before posting.");
    }
    setActionId(journalId);
    setError(null);
    try {
      await postJournal(journalId);
      await loadJournals();
    } finally {
      setActionId(null);
    }
  }

  async function handleImportPreview() {
    if (!importFile) {
      return;
    }
    setImportBusy(true);
    setImportError(null);
    try {
      const data = await previewJournalImport(importFile);
      setImportPreview(data);
    } catch (err) {
      setImportPreview(null);
      setImportError(err instanceof Error ? err.message : "Failed to preview CSV.");
    } finally {
      setImportBusy(false);
    }
  }

  async function handleImportCommit() {
    if (!importFile || !importCanCommit) {
      return;
    }
    setImportBusy(true);
    setImportError(null);
    try {
      const journal = await commitJournalImport(importFile);
      setImportOpen(false);
      resetImport();
      setSuccess(
        journal.journal_number
          ? `Imported ${journal.journal_number}.`
          : "Imported SimplePay journal.",
      );
      await loadJournals();
    } catch (err) {
      setImportError(err instanceof Error ? err.message : "Failed to import CSV.");
    } finally {
      setImportBusy(false);
    }
  }

  async function handleVoid() {
    if (!current || !voidTarget || !journals.some((entry) => entry.id === voidTarget.id && entry.status === "posted")) {
      return;
    }
    setActionId(voidTarget.id);
    setError(null);
    try {
      await voidJournal(voidTarget.id);
      setVoidTarget(null);
      await loadJournals();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to void journal.");
    } finally {
      setActionId(null);
    }
  }

  // Reads the latest openViewJournal without re-running the deep link on every render.
  const openDeepLink = useEffectEvent((journalId: string) => void openViewJournal(journalId));
  useEffect(() => {
    if (!user) return;
    const record = new URLSearchParams(window.location.search).get("record");
    if (record) openDeepLink(record);
  }, [user]);

  async function openViewJournal(journalId: string) {
    setError(null);
    try {
      const journal = await getJournal(journalId);
      setViewJournal(journal);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load journal.");
    }
  }

  const rows: JournalRow[] = journals.map((entry) => ({
    id: entry.id,
    entry_date: formatDate(entry.entry_date),
    journal_number: entry.journal_number ?? "—",
    narration: entry.memo ?? "—",
    source: entry.source ?? "—",
    status: statusLabel(entry.status),
    debit: formatZarAmount(entry.debit_total_zar),
    credit: formatZarAmount(entry.credit_total_zar),
    actions: entry.id,
  }));

  return (
    <Stack gap={6}>
      {confirmation}
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Journals</h1>
          <p className="cds--type-body-01">Manual and system journal entries.</p>
        </div>
        {canMutate ? (
          <div className="firstout-catalogue-actions">
            <Button
              kind="secondary"
              onClick={() => {
                resetImport();
                setError(null);
                setImportOpen(true);
              }}
            >
              Import CSV
            </Button>
            <Button
              onClick={() => {
                resetCreateForm();
                setError(null);
                setCreateOpen(true);
              }}
            >
              Create journal
            </Button>
          </div>
        ) : null}
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      {success ? (
        <InlineNotification
          kind="success"
          title="Imported"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
          lowContrast
        />
      ) : null}

      {loading ? (
        <PageLoading
          label="Loading journals…"
          title="Journals"
          description="General ledger journal entries"
          columns={TABLE_HEADERS.map(({ header }) => header)}
          pagination
        />
      ) : total === 0 ? (
        <InlineNotification
          kind="info"
          title="No journals"
          subtitle="No journal entries have been posted yet."
          hideCloseButton
          lowContrast
        />
      ) : (
        <>
        <StaleRows stale={journalsQuery.isPlaceholderData}>
        <DataTable rows={rows} headers={[...TABLE_HEADERS]}>
          {({ rows: tableRows, headers, getTableProps, getHeaderProps, getRowProps }) => (
            <TableContainer title="Journals" description="General ledger journal entries">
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
                    const entry = journalById[row.id];
                    const busy = actionId === row.id;
                    return (
                      <TableRow
                        {...getRowProps({ row })}
                        key={row.id}
                        onClick={() => {
                          void openViewJournal(row.id);
                        }}
                        style={{ cursor: entry ? "pointer" : undefined }}
                      >
                        {row.cells.map((cell) => {
                          if (cell.info.header === "status" && entry) {
                            return (
                              <TableCell key={cell.id}>
                                <Tag type={statusTagType(entry.status)}>
                                  {statusLabel(entry.status)}
                                </Tag>
                              </TableCell>
                            );
                          }
                          if (cell.info.header === "actions" && entry) {
                            return (
                              <TableCell key={cell.id}>
                                <Stack gap={3} orientation="horizontal">
                                  <Button
                                    kind="ghost"
                                    size="sm"
                                    onClick={(event) => {
                                      event.stopPropagation();
                                      void openViewJournal(entry.id);
                                    }}
                                  >
                                    View
                                  </Button>
                                  {canMutate && entry.status === "draft" ? (
                                    <Button
                                      kind="ghost"
                                      size="sm"
                                      disabled={!current || busy}
                                      onClick={(event) => {
                                        event.stopPropagation();
                                        confirm(event.currentTarget, {
                                          heading: "Post journal?",
                                          description: `Post ${entry.journal_number ?? "this journal"} to the ledger. A posted manual journal requires a reversal to undo it.`,
                                          primaryText: "Post journal",
                                          onSubmit: () => handlePost(entry.id),
                                        });
                                      }}
                                    >
                                      {busy ? "Posting…" : "Post"}
                                    </Button>
                                  ) : null}
                                  {canMutate &&
                                  entry.status === "posted" &&
                                  entry.document_type === "manual" ? (
                                    <Button
                                      kind="ghost"
                                      size="sm"
                                      disabled={!current || busy}
                                      onClick={(event) => {
                                        event.stopPropagation();
                                        setError(null);
                                        setVoidTarget(entry);
                                      }}
                                    >
                                      Void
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
        </StaleRows>
        <Pagination
          page={page}
          pageSize={pageSize}
          pageSizes={[10, 25, 50]}
          totalItems={total}
          onChange={({ page: nextPage, pageSize: nextSize }) => {
            setPage(nextPage);
            setPageSize(nextSize);
          }}
        />
        </>
      )}

      <Modal
        open={importOpen}
        modalHeading="Import CSV"
        primaryButtonText={
          importBusy
            ? importPreview
              ? "Importing…"
              : "Previewing…"
            : importPreview
              ? "Commit"
              : "Preview"
        }
        secondaryButtonText="Cancel"
        primaryButtonDisabled={
          !importFile ||
          importBusy ||
          (importPreview !== null && !importCanCommit)
        }
        onRequestClose={() => {
          setImportOpen(false);
          resetImport();
        }}
        onRequestSubmit={() => {
          if (importPreview) {
            void handleImportCommit();
          } else {
            void handleImportPreview();
          }
        }}
        size="lg"
      >
        <Stack gap={5}>
          <div>
            <p className="cds--label">SimplePay journal CSV</p>
            <p className="cds--helper-text">
              Date, Narration, Account, Debit, and Credit columns. Posted as source
              import:simplepay. One import per calendar month.
            </p>
            <FileUploaderDropContainer
              accept={[".csv", "text/csv"]}
              labelText="Drag and drop a CSV here or click to upload"
              multiple={false}
              disabled={importBusy}
              onAddFiles={(_, { addedFiles }) => {
                const next = addedFiles[0];
                setImportFile(next ?? null);
                setImportPreview(null);
                setImportError(null);
              }}
            />
            {importFile ? (
              <FileUploaderItem
                name={importFile.name}
                status="complete"
                onDelete={
                  importBusy
                    ? undefined
                    : () => {
                        setImportFile(null);
                        setImportPreview(null);
                        setImportError(null);
                      }
                }
              />
            ) : null}
          </div>

          {importError ? (
            <InlineNotification
              kind="error"
              title="Import"
              subtitle={importError}
              onCloseButtonClick={() => setImportError(null)}
              lowContrast
            />
          ) : null}

          {importPreview ? (
            <Stack gap={4}>
              <p className="cds--type-body-01">
                Date: {formatDate(importPreview.entry_date)}
              </p>
              <p className="cds--type-body-01">
                Narration: {importPreview.narration || "—"}
              </p>
              <p className="cds--type-body-01">
                Debit {formatZarAmount(importPreview.debit_total)} · Credit{" "}
                {formatZarAmount(importPreview.credit_total)}
              </p>
              <Tag type={importPreview.balanced ? "green" : "red"}>
                {importPreview.balanced ? "Balanced" : "Unbalanced"}
              </Tag>
              {importPreview.errors.length > 0 ? (
                <TableContainer
                  title={`Errors (${importPreview.errors.length})`}
                  description="Fix the CSV and preview again. Commit stays disabled."
                >
                  <Table>
                    <TableHead>
                      <TableRow>
                        <TableHeader>Row</TableHeader>
                        <TableHeader>Message</TableHeader>
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {importPreview.errors.map((entry, index) => (
                        <TableRow key={`${entry.row}-${index}`}>
                          <TableCell>{entry.row}</TableCell>
                          <TableCell>{entry.message}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </TableContainer>
              ) : null}
              {importPreview.lines.length > 0 ? (
                <TableContainer title="Preview lines">
                  <Table>
                    <TableHead>
                      <TableRow>
                        <TableHeader>Row</TableHeader>
                        <TableHeader>Account</TableHeader>
                        <TableHeader>Debit</TableHeader>
                        <TableHeader>Credit</TableHeader>
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {importPreview.lines.map((line) => (
                        <TableRow key={`${line.row}-${line.account_code}`}>
                          <TableCell>{line.row}</TableCell>
                          <TableCell>{line.account_code}</TableCell>
                          <TableCell>{formatZarAmount(line.debit_zar)}</TableCell>
                          <TableCell>{formatZarAmount(line.credit_zar)}</TableCell>
                        </TableRow>
                      ))}
                    </TableBody>
                  </Table>
                </TableContainer>
              ) : null}
            </Stack>
          ) : null}
        </Stack>
      </Modal>

      <Modal
        open={createOpen}
        modalHeading="Create journal"
        primaryButtonText={
          saving ? "Saving…" : createStatus === "posted" ? "Post journal" : "Save draft"
        }
        secondaryButtonText="Cancel"
        primaryButtonDisabled={saving || !formValid}
        onRequestClose={() => setCreateOpen(false)}
        onRequestSubmit={() => void handleCreate()}
        size="lg"
      >
        <Stack gap={5}>
          <TextInput
            id="journal-entry-date"
            labelText="Date"
            type="date"
            value={entryDate}
            onChange={(event) => setEntryDate(event.target.value)}
            required
          />
          <TextInput
            id="journal-memo"
            labelText="Narration"
            value={memo}
            onChange={(event) => setMemo(event.target.value)}
          />
          <Select
            id="journal-status"
            labelText="Status"
            value={createStatus}
            onChange={(event) => setCreateStatus(event.target.value as CreateStatus)}
          >
            <SelectItem value="posted" text="Posted" />
            <SelectItem value="draft" text="Draft" />
          </Select>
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
                  <Select
                    id={`journal-line-account-${index}`}
                    labelText={index === 0 ? "Account" : ""}
                    hideLabel={index > 0}
                    value={line.account_id}
                    onChange={(event) => updateLine(index, { account_id: event.target.value })}
                  >
                    <SelectItem value="" text="Select an account" />
                    {activeAccounts.map((account) => (
                      <SelectItem
                        key={account.id}
                        value={account.id}
                        text={`${account.code} ${account.name}`}
                      />
                    ))}
                  </Select>
                  <TextInput
                    id={`journal-line-debit-${index}`}
                    labelText={index === 0 ? "Debit" : ""}
                    hideLabel={index > 0}
                    value={line.debit_zar}
                    onChange={(event) => updateLine(index, { debit_zar: event.target.value })}
                  />
                  <TextInput
                    id={`journal-line-credit-${index}`}
                    labelText={index === 0 ? "Credit" : ""}
                    hideLabel={index > 0}
                    value={line.credit_zar}
                    onChange={(event) => updateLine(index, { credit_zar: event.target.value })}
                  />
                  {lines.length > 2 ? (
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
          <div>
            <p className="cds--type-productive-heading-02">Totals</p>
            <p className="cds--type-body-01">Debit: {formatZarCents(totals.debit)}</p>
            <p className="cds--type-body-01">Credit: {formatZarCents(totals.credit)}</p>
            {!balanced && lines.length >= 2 ? (
              <p className="cds--type-body-01 cds--text-error">
                Debit and credit totals must match.
              </p>
            ) : null}
          </div>
        </Stack>
      </Modal>

      <Modal
        open={viewJournal !== null}
        modalHeading={
          viewJournal?.journal_number
            ? `Journal ${viewJournal.journal_number}`
            : "Journal details"
        }
        passiveModal
        onRequestClose={() => setViewJournal(null)}
        size="lg"
      >
        {viewJournal ? (
          <Stack gap={4}>
            <p className="cds--type-body-01">Date: {formatDate(viewJournal.entry_date)}</p>
            <p className="cds--type-body-01">
              Status:{" "}
              <Tag type={statusTagType(viewJournal.status)}>
                {statusLabel(viewJournal.status)}
              </Tag>
            </p>
            <p className="cds--type-body-01">Source: {viewJournal.source ?? "—"}</p>
            <p className="cds--type-body-01">Narration: {viewJournal.memo ?? "—"}</p>
            <TableContainer title="Lines">
              <Table>
                <TableHead>
                  <TableRow>
                    <TableHeader>Account</TableHeader>
                    <TableHeader>Debit</TableHeader>
                    <TableHeader>Credit</TableHeader>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {viewJournal.lines.map((line) => (
                    <TableRow key={line.id}>
                      <TableCell>
                        {line.account_code} {line.account_name}
                      </TableCell>
                      <TableCell>{formatZarAmount(line.debit_zar)}</TableCell>
                      <TableCell>{formatZarAmount(line.credit_zar)}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </TableContainer>
            <p className="cds--type-body-01">
              <strong>
                Debit {formatZarAmount(viewJournal.debit_total_zar)} · Credit{" "}
                {formatZarAmount(viewJournal.credit_total_zar)}
              </strong>
            </p>
            <BooksHistory documentType="journal" documentId={viewJournal.id} />
          </Stack>
        ) : null}
      </Modal>

      <Modal
        open={voidTarget !== null}
        modalHeading="Void journal"
        primaryButtonText={actionId === voidTarget?.id ? "Voiding…" : "Void"}
        secondaryButtonText="Cancel"
        danger
        primaryButtonDisabled={!current || actionId !== null}
        onRequestClose={() => setVoidTarget(null)}
        onRequestSubmit={() => void handleVoid()}
      >
        <p className="cds--type-body-01">
          Void <strong>{voidTarget?.journal_number ?? "this journal"}</strong>? A reversing journal
          will be posted. The original entry stays in the list as voided.
        </p>
      </Modal>
    </Stack>
  );
}
