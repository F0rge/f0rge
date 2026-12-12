"use client";
import { useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useRouter } from "next/navigation";
import {
  Button,
  FileUploaderDropContainer,
  FileUploaderItem,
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
} from "@carbon/react";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { ErrorNotice } from "@/components/error-notice";
import { createWorkspaceTable } from "@/components/record-workspace";
import {
  canMutateBooks,
  commitJournalImport,
  formatZarAmount,
  postJournal,
  previewJournalImport,
  voidJournal,
  downloadJournalsCsv,
  type JournalDocumentType,
  type JournalImportPreview,
  type JournalListItem,
  type JournalStatus,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { formatDate } from "@/lib/dates";
import { EntryPanel } from "./entry-panel";
import type { Period } from "../books/period-bar";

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

const STATUSES: JournalStatus[] = ["draft", "posted", "voided"];
export const DOCUMENT_TYPES: Record<JournalDocumentType, string> = {
  manual: "Manual",
  invoice: "Invoice",
  credit_note: "Credit note",
  bill: "Bill",
  payment: "Payment",
  stock_adjustment: "Stock adjustment",
};

interface JournalsContext {
  canMutate: boolean;
  actionId: string | null;
  view: (journalId: string) => void;
  post: (entry: JournalListItem, launcher: HTMLElement) => void;
  voidEntry: (entry: JournalListItem) => void;
}

const JournalsTable = createWorkspaceTable<JournalListItem, JournalsContext>({
  id: "journals",
  title: "All journals",
  plural: "journals",
  singular: "journal",
  source: { kind: "server", resource: "journals" },
  defaultSort: "-entry_date",
  getRowId: (entry) => entry.id,
  getRowLabel: (entry) => entry.journal_number ?? "Journal",
  searchPlaceholder: "Search by number, narration or source",
  empty: { title: "No journals", description: "No journal entries have been posted yet." },
  fields: [
    { key: "entry_date", label: "Date", type: "date" },
    { key: "journal_number", label: "Number", type: "text", nullable: true },
    { key: "memo", label: "Narration", type: "text", nullable: true },
    // Free text: manual, import:simplepay and the system sources.
    { key: "source", label: "Source", type: "text", nullable: true },
    {
      key: "status",
      label: "Status",
      type: "enum",
      quick: true,
      allLabel: "All statuses",
      options: STATUSES.map((status) => ({ value: status, label: statusLabel(status) })),
    },
    {
      key: "document_type",
      label: "Type",
      type: "enum",
      quick: true,
      allLabel: "All types",
      options: Object.entries(DOCUMENT_TYPES).map(([value, label]) => ({ value, label })),
    },
    { key: "debit_total_zar", label: "Debit", type: "number" },
    { key: "credit_total_zar", label: "Credit", type: "number" },
    { key: "created_at", label: "Created", type: "date" },
  ],
  columns: [
    { key: "entry_date", label: "Date", sortable: true, render: (entry) => formatDate(entry.entry_date) },
    {
      key: "journal_number",
      label: "Number",
      sortable: true,
      render: (entry) => entry.journal_number ?? "—",
    },
    { key: "memo", label: "Narration", sortable: true, render: (entry) => entry.memo ?? "—" },
    { key: "source", label: "Source", sortable: true, render: (entry) => entry.source ?? "—" },
    {
      key: "status",
      label: "Status",
      sortable: true,
      render: (entry) => <Tag type={statusTagType(entry.status)}>{statusLabel(entry.status)}</Tag>,
    },
    {
      key: "debit_total_zar",
      label: "Debit",
      numeric: true,
      sortable: true,
      render: (entry) => formatZarAmount(entry.debit_total_zar),
    },
    {
      key: "credit_total_zar",
      label: "Credit",
      numeric: true,
      sortable: true,
      render: (entry) => formatZarAmount(entry.credit_total_zar),
    },
    {
      key: "actions",
      label: "",
      render: (entry, { canMutate, actionId, view, post, voidEntry }, { current }) => (
        <Stack gap={3} orientation="horizontal">
          <Button id={"journal-view-" + entry.id} kind="ghost" size="sm" onClick={() => view(entry.id)}>
            View
          </Button>
          {canMutate && entry.status === "draft" ? (
            <Button kind="ghost" size="sm" href={"/ledger/journals/" + entry.id}>
              Edit
            </Button>
          ) : null}
          {canMutate && entry.status === "draft" ? (
            <Button
              kind="ghost"
              size="sm"
              disabled={!current || actionId === entry.id}
              onClick={(event) => post(entry, event.currentTarget)}
            >
              {actionId === entry.id ? "Posting…" : "Post"}
            </Button>
          ) : null}
          {canMutate &&
          entry.status === "posted" &&
          entry.document_type === "manual" &&
          entry.source !== "void" ? (
            <Button
              kind="ghost"
              size="sm"
              disabled={!current || actionId === entry.id}
              onClick={() => voidEntry(entry)}
            >
              Void
            </Button>
          ) : null}
        </Stack>
      ),
    },
  ],
});

function useRefreshBooks() {
  const client = useQueryClient();
  return () =>
    Promise.all(
      [
        "record-workspace",
        "books-events",
        "books-ledger",
        "account-ledger",
        "books-pre-lock",
        "journal",
        "reports",
      ].map((k) => client.invalidateQueries({ queryKey: [k] })),
    );
}

export function PayrollImport({ open: importOpen, close }: { open: boolean; close: () => void }) {
  const loadJournals = useRefreshBooks();
  const [importFile, setImportFile] = useState<File | null>(null);
  const [importPreview, setImportPreview] = useState<JournalImportPreview | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [importBusy, setImportBusy] = useState(false);
  const [success, setSuccess] = useState<string | null>(null);
  function resetImport() {
    setImportFile(null);
    setImportPreview(null);
    setImportError(null);
    setImportBusy(false);
  }

  const importCanCommit =
    importPreview !== null && importPreview.balanced && importPreview.errors.length === 0;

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
      const journals = await commitJournalImport(importFile);
      close();
      resetImport();
      setSuccess(`Imported ${journals.map((j) => j.journal_number ?? "a journal").join(", ")}.`);
      await loadJournals();
    } catch (err) {
      setImportError(err instanceof Error ? err.message : "Failed to import CSV.");
    } finally {
      setImportBusy(false);
    }
  }

  return (
    <>
      {success ? (
        <InlineNotification
          kind="success"
          title="Imported"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
          lowContrast
        />
      ) : null}
      <Modal
        open={importOpen}
        modalHeading="Import CSV"
        primaryButtonText={
          importBusy ? (importPreview ? "Importing…" : "Previewing…") : importPreview ? "Commit" : "Preview"
        }
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!importFile || importBusy || (importPreview !== null && !importCanCommit)}
        onRequestClose={() => {
          close();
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
              Date, Narration, Account, Debit, and Credit columns. Posted as source import:simplepay, one
              journal per date in the file. Each month imports once.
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
              {importPreview.journals.length > 1 ? (
                <div>
                  <p className="cds--type-body-01">
                    This file has {importPreview.journals.length} dates. Importing posts one journal per date:
                  </p>
                  <ul>
                    {importPreview.journals.map((j) => (
                      <li key={j.entry_date} className="cds--type-body-01">
                        {formatDate(j.entry_date)} · {j.narration} · {j.line_count} lines · Debit{" "}
                        {formatZarAmount(j.debit_total)} · Credit {formatZarAmount(j.credit_total)}
                      </li>
                    ))}
                  </ul>
                </div>
              ) : (
                <>
                  <p className="cds--type-body-01">Date: {formatDate(importPreview.entry_date)}</p>
                  <p className="cds--type-body-01">Narration: {importPreview.narration || "—"}</p>
                </>
              )}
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
    </>
  );
}

/** The entry panel with its post and reverse actions; `record` in the URL opens it. */
export function useJournalActions(p: Period) {
  const canMutate = canMutateBooks(useAuth().user);
  const loadJournals = useRefreshBooks();
  const [error, setError] = useState<string | null>(null);
  const [voidTarget, setVoidTarget] = useState<JournalListItem | null>(null);
  const record = p.search.get("record");
  // The URL controls the panel. Closing it unmounts Carbon's modal immediately,
  // so its exit animation cannot return focus to the row that opened it.
  const launcher = useRef<HTMLElement | null>(null);
  const previous = useRef(record);
  const view = (id: string) => {
    const target = document.activeElement;
    launcher.current = target instanceof HTMLElement && target !== document.body ? target : null;
    p.set({ record: id, success: null, entry: null, view: "journals" }, true);
  };
  useEffect(() => {
    const closed = previous.current;
    previous.current = record;
    if (record || !closed) return;
    const target = launcher.current;
    launcher.current = null;
    const fallback =
      document.getElementById("journal-view-" + closed) ?? document.getElementById("journals-search");
    (target?.isConnected ? target : fallback)?.focus();
  }, [record]);
  const { confirm, confirmation } = useActionConfirmation();
  const [actionId, setActionId] = useState<string | null>(null);
  async function handlePost(journalId: string) {
    setActionId(journalId);
    setError(null);
    try {
      await postJournal(journalId);
      await loadJournals();
    } finally {
      setActionId(null);
    }
  }

  async function handleVoid() {
    if (!voidTarget) {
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

  const post = (entry: JournalListItem, launcher: HTMLElement) =>
    confirm(launcher, {
      heading: "Post journal?",
      description: `Post ${entry.journal_number ?? "this journal"} to the ledger. A posted manual journal requires a reversal to undo it.`,
      primaryText: "Post journal",
      onSubmit: () => handlePost(entry.id),
    });
  const panel = (
    <>
      {record && (
        <EntryPanel
          p={p}
          id={record}
          post={post}
          reverse={setVoidTarget}
          close={() => p.set({ record: null, success: null })}
        />
      )}
      {confirmation}
      <Modal
        open={voidTarget !== null}
        modalHeading="Void journal"
        primaryButtonText={actionId === voidTarget?.id ? "Voiding…" : "Void"}
        secondaryButtonText="Cancel"
        danger
        primaryButtonDisabled={actionId !== null}
        onRequestClose={() => setVoidTarget(null)}
        onRequestSubmit={() => void handleVoid()}
      >
        <p className="cds--type-body-01">
          Void <strong>{voidTarget?.journal_number ?? "this journal"}</strong>? A reversing journal will be
          posted. The original entry stays in the list as voided.
        </p>
      </Modal>
    </>
  );
  return {
    canMutate,
    record,
    view,
    post,
    voidEntry: setVoidTarget,
    actionId,
    error,
    setError,
    panel,
  };
}

export function JournalList({ p }: { p: Period }) {
  const router = useRouter();
  const { canMutate, record, view, post, voidEntry, actionId, error, setError, panel } = useJournalActions(p);
  const range = p.range.from + "~" + p.range.to;
  const search = p.search.toString();
  const followPeriod =
    !!p.search.get("period") &&
    p.search.get("journalRange") !== range &&
    p.search.get("journals.match") !== "any";
  useEffect(() => {
    if (!followPeriod || !p.valid) return;
    const next = new URLSearchParams(search);
    next.set("journalRange", range);
    router.replace(
      "/ledger?" +
        JournalsTable.search(next, (q) => ({
          filters: [
            ...q.filters.filter((f) => f.field !== "entry_date"),
            { field: "entry_date", operator: "gte", value: p.range.from },
            { field: "entry_date", operator: "lte", value: p.range.to },
          ],
        })),
      { scroll: false },
    );
  }, [search, followPeriod, p.valid, p.range.from, p.range.to, range, router]);
  return (
    <div className="book-stack">
      <ErrorNotice error={error} onClose={() => setError(null)} />
      {!followPeriod && (
        <JournalsTable
          activeId={record}
          rowOpensDialog
          onRowOpen={(entry) => view(entry.id)}
          headerActions={
            <Button
              kind="ghost"
              size="sm"
              onClick={() =>
                downloadJournalsCsv(p.range.from, p.range.to).catch((err) => setError(err.message))
              }
            >
              Download period CSV
            </Button>
          }
          context={{ canMutate, actionId, view, post, voidEntry }}
        />
      )}
      {panel}
    </div>
  );
}
