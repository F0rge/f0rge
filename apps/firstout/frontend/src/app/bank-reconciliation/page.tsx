"use client";

import { formatDate } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { ErrorNotice } from "@/components/error-notice";
import { GuardedDraftModal } from "@/components/guarded-draft-modal";
import { ActionModal } from "@/components/action-modal";
import { PageLoading } from "@/components/page-loading";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import {
  Button,
  Checkbox,
  FileUploaderDropContainer,
  FileUploaderItem,
  InlineNotification,
  Modal,
  Select,
  SelectItem,
  Stack,
  Tag,
  TextInput,
} from "@carbon/react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import {
  applyRule,
  canMutateBooks,
  deleteBankImport,
  formatFxGainLoss,
  formatZarAmount,
  getBankImport,
  getBankStatementBalance,
  listAccountOptions,
  listBankImports,
  listBankMatchCandidates,
  listUnmatchedCounts,
  listUnmatchedLines,
  confirmAutoMatch,
  createBankLineJournal,
  matchBankDocument,
  matchBankLine,
  previewAutoMatch,
  recodeLine,
  setBankLineExclusion,
  splitBankLine,
  unmatchBankLine,
  uploadBankImport,
  updateBankStatementClosing,
  type AccountOption,
  type BankImport,
  type AutoMatchPreviewItem,
  type BankDocumentSuggestion,
  type BankImportLine,
  type BankImportSummary,
  type BankStatementBalance,
  type BankStatementClosing,
  type BankUnmatchedCount,
  type BankMatchCandidates,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";

import {
  bankCodingAccounts,
  bankLineValue,
  documentMatchPlan,
  exactDocumentSuggestion,
  offersSplit,
  foreignMatchQuote,
  isLineMatched,
  lineStatus,
  lineSuggestion,
  splitLeftToAllocate,
  STATUS_KINDS,
  unmatchDescription,
  unmatchedQueueStatus,
} from "./bank-lines";
import { BankRulesModal } from "./bank-rules-modal";
import { EMPTY_CLOSING, StatementBalance, StatementClosingFields } from "./bank-statement";

function accountLabel(account: Pick<AccountOption, "code" | "name">): string {
  return `${account.code} ${account.name}`;
}

function LineActions({
  line,
  canMutate,
  matchingDocument,
  onMatch,
  onMatchDocument,
  onSplit,
  onApply,
  onCreateJournal,
  onRecode,
  onUnmatch,
  onToggleExclusion,
  changingExclusion,
}: {
  line: BankImportLine;
  canMutate: boolean;
  matchingDocument: boolean;
  onMatch: () => void;
  onMatchDocument: (launcher: HTMLElement) => void;
  onSplit: () => void;
  onApply: () => void;
  onCreateJournal: () => void;
  onRecode: () => void;
  onUnmatch: (launcher: HTMLElement) => void;
  onToggleExclusion: (launcher: HTMLElement) => void;
  changingExclusion: boolean;
}) {
  if (!canMutate) {
    return null;
  }
  const unmatched = !isLineMatched(line) && !line.excluded_at;
  const paymentNumber = line.suggested_payment_exact ? line.suggested_payment_number : null;
  const suggestion = exactDocumentSuggestion(line);
  return (
    <Stack gap={2} orientation="horizontal">
      {unmatched && paymentNumber ? (
        <Button kind="primary" size="sm" onClick={onMatch}>
          Match payment {paymentNumber}
        </Button>
      ) : null}
      {unmatched && suggestion ? (
        <Button kind="primary" size="sm" disabled={matchingDocument} onClick={(event) => onMatchDocument(event.currentTarget)}>
          {matchingDocument ? "Matching…" : `Match to ${suggestion.document_number}`}
        </Button>
      ) : null}
      {unmatched && offersSplit(line) ? (
        <Button kind="tertiary" size="sm" onClick={onSplit}>
          Split
        </Button>
      ) : null}
      {unmatched && line.suggested_rule_id && !line.suggested_rule_blocked ? (
        <Button kind="tertiary" size="sm" onClick={onApply}>
          Apply rule
        </Button>
      ) : null}
      {unmatched && !paymentNumber ? (
        <Button kind="ghost" size="sm" onClick={onMatch}>
          Match
        </Button>
      ) : null}
      {unmatched ? (
        <Button kind="ghost" size="sm" title="Post this line to one account, for a fee or interest" onClick={onCreateJournal}>
          Create journal
        </Button>
      ) : null}
      {line.matched_journal_id && !line.matched_payment_id ? (
        <Button kind="ghost" size="sm" onClick={onRecode}>
          Recode
        </Button>
      ) : null}
      {isLineMatched(line) ? (
        <Button kind="danger--ghost" size="sm" onClick={(event) => onUnmatch(event.currentTarget)}>
          Unmatch
        </Button>
      ) : null}
      {!isLineMatched(line) ? (
        <Button
          kind="ghost"
          size="sm"
          title={line.excluded_at ? undefined : "Not a transaction of this account"}
          disabled={changingExclusion}
          onClick={(event) => onToggleExclusion(event.currentTarget)}
        >
          {line.excluded_at ? "Restore line" : "Exclude line"}
        </Button>
      ) : null}
    </Stack>
  );
}

interface LineActionsContext {
  canMutate: boolean;
  matchingDocumentIds: ReadonlySet<string>;
  changingExclusionId: string | null;
  onMatch: (line: BankImportLine) => void;
  onMatchDocument: (launcher: HTMLElement, line: BankImportLine) => void;
  onSplit: (line: BankImportLine) => void;
  onApply: (line: BankImportLine) => void;
  onCreateJournal: (line: BankImportLine) => void;
  onRecode: (line: BankImportLine) => void;
  onUnmatch: (launcher: HTMLElement, line: BankImportLine) => void;
  onToggleExclusion: (launcher: HTMLElement, line: BankImportLine) => void;
}

const LINE_FIELDS: WorkspaceField[] = [
  { key: "transaction_date", label: "Date", type: "date" },
  { key: "description", label: "Description", type: "text" },
  { key: "reference", label: "Reference", type: "text", nullable: true },
  { key: "amount_zar", label: "Amount", type: "number" },
];

const lineColumns = [
  { key: "transaction_date", label: "Date", sortable: true, render: (line: BankImportLine) => formatDate(line.transaction_date) },
  { key: "description", label: "Description", sortable: true, render: (line: BankImportLine) => line.description },
  { key: "reference", label: "Reference", sortable: true, render: (line: BankImportLine) => line.reference ?? "—" },
  {
    key: "amount_zar", label: "Amount", numeric: true, sortable: true,
    render: (line: BankImportLine) => formatZarAmount(line.amount_zar),
  },
];

function renderLineActions(line: BankImportLine, context: LineActionsContext) {
  return (
    <LineActions
      line={line}
      canMutate={context.canMutate}
      matchingDocument={context.matchingDocumentIds.has(line.id)}
      onMatch={() => context.onMatch(line)}
      onMatchDocument={(launcher) => context.onMatchDocument(launcher, line)}
      onSplit={() => context.onSplit(line)}
      onApply={() => context.onApply(line)}
      onCreateJournal={() => context.onCreateJournal(line)}
      onRecode={() => context.onRecode(line)}
      onUnmatch={(launcher) => context.onUnmatch(launcher, line)}
      changingExclusion={context.changingExclusionId === line.id}
      onToggleExclusion={(launcher) => context.onToggleExclusion(launcher, line)}
    />
  );
}

const UnmatchedTable = createWorkspaceTable<BankImportLine, LineActionsContext>({
  id: "unmatched",
  title: "Unmatched queue",
  plural: "unmatched lines",
  singular: "unmatched line",
  source: { kind: "rows" },
  defaultSort: "-transaction_date",
  getRowId: (line) => line.id,
  getRowLabel: (line) => line.description,
  searchPlaceholder: "Search description, reference or suggestion",
  getValue: bankLineValue,
  fields: [...LINE_FIELDS, { key: "suggestion", label: "Suggestion", type: "text" }],
  columns: [
    ...lineColumns,
    { key: "suggestion", label: "Suggestion", sortable: true, render: (line) => lineSuggestion(line) },
    { key: "actions", label: "", render: renderLineActions },
  ],
});

const EMPTY_LINES: BankImportLine[] = [];

const ImportLinesTable = createWorkspaceTable<BankImportLine, LineActionsContext>({
  id: "lines",
  title: "Import lines",
  plural: "import lines",
  singular: "import line",
  source: { kind: "rows" },
  defaultSort: "transaction_date",
  getRowId: (line) => line.id,
  getRowLabel: (line) => line.description,
  searchPlaceholder: "Search description, reference or status",
  empty: { title: "No lines", description: "This import has no bank lines." },
  getValue: bankLineValue,
  fields: [
    ...LINE_FIELDS,
    { key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses", options: STATUS_KINDS },
    // Search reads the status as shown (payment, journal and rule names).
    { key: "status_text", label: "Status detail", type: "text" },
  ],
  columns: [
    ...lineColumns,
    {
      key: "status", label: "Status", sortable: true,
      render: (line) => <Tag type={isLineMatched(line) ? "green" : "gray"}>{lineStatus(line)}</Tag>,
    },
    { key: "actions", label: "", render: renderLineActions },
  ],
});

export default function BankReconciliationPage() {
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const [accounts, setAccounts] = useState<AccountOption[]>([]);
  const [accountId, setAccountId] = useState("");
  const [unmatchedCounts, setUnmatchedCounts] = useState<BankUnmatchedCount[]>([]);
  const [queue, setQueue] = useState<{ accountId: string; lines: BankImportLine[]; error: Error | null } | null>(null);
  const [queueRetry, setQueueRetry] = useState(0);
  const [listError, setListError] = useState<Error | null>(null);
  const [imports, setImports] = useState<BankImportSummary[]>([]);
  const [selectedImport, setSelectedImport] = useState<BankImport | null>(null);
  const [loading, setLoading] = useState(true);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [uploadClosing, setUploadClosing] = useState<BankStatementClosing>(EMPTY_CLOSING);
  const uploadLauncher = useRef<HTMLButtonElement>(null);
  const [editClosing, setEditClosing] = useState<BankStatementClosing | null>(null);
  const [initialClosing, setInitialClosing] = useState<BankStatementClosing>(EMPTY_CLOSING);
  const editClosingLauncher = useRef<HTMLButtonElement>(null);
  const [statement, setStatement] = useState<{
    accountId: string;
    comparison: BankStatementBalance | null;
    error: string | null;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [files, setFiles] = useState<File[]>([]);
  const [changingExclusionId, setChangingExclusionId] = useState<string | null>(null);
  const [matchLine, setMatchLine] = useState<BankImportLine | null>(null);
  const [matchCandidates, setMatchCandidates] = useState<BankMatchCandidates | null>(null);
  const [candidateError, setCandidateError] = useState<string | null>(null);
  const [suggestedMatch, setSuggestedMatch] = useState({ paymentId: "", documentId: "" });
  const [matchPaymentId, setMatchPaymentId] = useState("");
  const [matchJournalId, setMatchJournalId] = useState("");
  const [matchDocumentId, setMatchDocumentId] = useState("");
  const [settleInFull, setSettleInFull] = useState(false);
  const [differenceAccountId, setDifferenceAccountId] = useState("");
  const [foreignAmount, setForeignAmount] = useState("");
  const [journalLine, setJournalLine] = useState<BankImportLine | null>(null);
  const [journalAccountId, setJournalAccountId] = useState("");
  const [journalMemo, setJournalMemo] = useState("");
  const [postingJournal, setPostingJournal] = useState(false);
  const [matching, setMatching] = useState(false);
  const [matchingDocumentIds, setMatchingDocumentIds] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const matchingDocumentsRef = useRef(new Set<string>());
  const { confirm, confirmation } = useActionConfirmation();
  const [rulesOpen, setRulesOpen] = useState(false);
  const [applyImportId, setApplyImportId] = useState<string | null>(null);
  const [applyLine, setApplyLine] = useState<BankImportLine | null>(null);
  const [applying, setApplying] = useState(false);
  const [recodeImportId, setRecodeImportId] = useState<string | null>(null);
  const [recodeLineRow, setRecodeLineRow] = useState<BankImportLine | null>(null);
  const [recodeAccountId, setRecodeAccountId] = useState("");
  const [recoding, setRecoding] = useState(false);
  const [splitLineRow, setSplitLineRow] = useState<BankImportLine | null>(null);
  const [splitAmounts, setSplitAmounts] = useState<Record<string, string>>({});
  const [splitting, setSplitting] = useState(false);
  const [autoPreview, setAutoPreview] = useState<AutoMatchPreviewItem[] | null>(null);
  const [autoSkipped, setAutoSkipped] = useState<string[]>([]);
  const [autoMatching, setAutoMatching] = useState(false);
  const importIdByLineRef = useRef<Record<string, string>>({});
  const selectedImportIdRef = useRef<string | null>(null);

  const bankAccounts = useMemo(
    () =>
      accounts
        .filter((account) => account.is_bank)
        .sort((left, right) => left.code.localeCompare(right.code)),
    [accounts],
  );

  const recodeAccounts = useMemo(
    () => bankCodingAccounts(accounts, accountId),
    [accounts, accountId],
  );

  const accountQueue = queue?.accountId === accountId ? queue : null;
  const unmatchedLines = accountQueue?.lines ?? EMPTY_LINES;
  const queueError = listError ?? accountQueue?.error ?? null;
  const queueLoading = !queueError && (loading || (Boolean(accountId) && !accountQueue));

  const unmatchedById = useMemo(
    () => new Map(unmatchedLines.map((line) => [line.id, line])),
    [unmatchedLines],
  );

  const rememberImportLines = useCallback((detail: BankImport) => {
    for (const line of detail.lines) {
      importIdByLineRef.current[line.id] = detail.id;
    }
  }, []);

  const loadLists = useCallback(async () => {
    setLoading(true);
    setListError(null);
    try {
      const [importList, accountList, counts] = await Promise.all([
        listBankImports(),
        listAccountOptions(),
        listUnmatchedCounts(),
      ]);
      const banks = accountList
        .filter((account) => account.is_bank)
        .sort((left, right) => left.code.localeCompare(right.code));
      setAccounts(accountList);
      setImports(importList);
      setUnmatchedCounts(counts);
      setAccountId((current) => {
        if (current && banks.some((account) => account.id === current)) {
          return current;
        }
        return banks[0]?.id ?? "";
      });
    } catch (err) {
      setListError(err instanceof Error ? err : new Error("Failed to load bank imports."));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (user) {
      void loadLists();
    }
  }, [user, loadLists]);

  useEffect(() => {
    selectedImportIdRef.current = selectedImport?.id ?? null;
  }, [selectedImport]);

  useEffect(() => {
    if (!user || !accountId) {
      setSelectedImport(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    void (async () => {
      try {
        const filtered = imports.filter((entry) => entry.account_id === accountId);
        if (filtered.length === 0) {
          setSelectedImport(null);
          return;
        }
        const currentId = selectedImportIdRef.current;
        const keepId =
          currentId && filtered.some((entry) => entry.id === currentId)
            ? currentId
            : filtered[0].id;
        const detail = await getBankImport(keepId);
        if (cancelled) {
          return;
        }
        rememberImportLines(detail);
        setSelectedImport(detail);
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : "Failed to load import.");
        }
      } finally {
        if (!cancelled) {
          setLoading(false);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [user, accountId, imports, rememberImportLines]);

  useEffect(() => {
    if (!user || !accountId) return;
    const controller = new AbortController();
    void listUnmatchedLines(accountId, controller.signal)
      .then((lines) => {
        if (!controller.signal.aborted) setQueue({ accountId, lines, error: null });
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setQueue({
            accountId, lines: EMPTY_LINES,
            error: err instanceof Error ? err : new Error("Failed to load unmatched lines."),
          });
        }
      });
    return () => controller.abort();
  }, [user, accountId, imports, queueRetry]);

  useEffect(() => {
    if (!user || !accountId) return;
    const controller = new AbortController();
    void getBankStatementBalance(accountId, controller.signal)
      .then((comparison) => {
        if (!controller.signal.aborted) setStatement({ accountId, comparison, error: null });
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setStatement({
            accountId, comparison: null,
            error: err instanceof Error ? err.message : "Could not load the statement balance.",
          });
        }
      });
    return () => controller.abort();
  }, [user, accountId, imports]);

  const filteredImports = useMemo(
    () => imports.filter((entry) => entry.account_id === accountId),
    [imports, accountId],
  );

  useEffect(() => {
    if (!matchLine) return;
    const controller = new AbortController();
    void listBankMatchCandidates(matchLine.import_id, matchLine.id, controller.signal)
      .then((candidates) => {
        if (controller.signal.aborted) return;
        setMatchCandidates(candidates);
        const suggestion = candidates.payments.find(
          (payment) => payment.id === matchLine.suggested_payment_id,
        );
        const top = matchLine.document_suggestions?.[0];
        const document = suggestion ? undefined : candidates.documents?.find((item) => item.document_id === top?.document_id);
        setSuggestedMatch({ paymentId: suggestion?.id ?? "", documentId: document?.document_id ?? "" });
        setMatchPaymentId(suggestion?.id ?? "");
        setMatchDocumentId(document?.document_id ?? "");
        setForeignAmount(document?.outstanding_foreign ?? "");
      })
      .catch((err: unknown) => {
        if (!controller.signal.aborted) {
          setCandidateError(err instanceof Error ? err.message : "Could not load matches.");
        }
      });
    return () => controller.abort();
  }, [matchLine]);

  const refreshAfterMutation = useCallback(
    async (importId: string | null) => {
      const [counts, importList] = await Promise.all([
        listUnmatchedCounts(),
        listBankImports(),
      ]);
      setUnmatchedCounts(counts);
      setImports(importList);
      if (importId) {
        const detail = await getBankImport(importId);
        rememberImportLines(detail);
        setSelectedImport(detail);
      }
    },
    [rememberImportLines],
  );

  async function resolveImportId(lineId: string): Promise<string | null> {
    const cached = unmatchedById.get(lineId)?.import_id ?? importIdByLineRef.current[lineId];
    if (cached) {
      return cached;
    }
    if (selectedImport?.lines.some((line) => line.id === lineId)) {
      return selectedImport.id;
    }
    for (const entry of filteredImports) {
      const detail = await getBankImport(entry.id);
      rememberImportLines(detail);
      if (detail.lines.some((line) => line.id === lineId)) {
        setSelectedImport(detail);
        return detail.id;
      }
    }
    return null;
  }

  function closeUpload() {
    setUploadOpen(false);
    setFiles([]);
    setUploadClosing(EMPTY_CLOSING);
  }

  async function handleUpload() {
    if (files.length === 0 || !accountId) return;
    setError(null);
    setSuccess(null);
    const result = await uploadBankImport(files[0], accountId, uploadClosing);
    rememberImportLines(result);
    const skipped = result.skipped_duplicate_count ?? 0;
    setSuccess(
      `Imported ${result.line_count} lines from ${result.filename} into ${result.account_code} ${result.account_name}.` +
        (skipped === 1 ? " 1 line was already imported and was skipped." :
          skipped > 1 ? ` ${skipped} lines were already imported and were skipped.` : ""),
    );
    closeUpload();
    setSelectedImport(result);
    await loadLists();
  }

  async function handleSaveClosing() {
    if (!selectedImport || !editClosing) return;
    await updateBankStatementClosing(selectedImport.id, editClosing);
    setEditClosing(null);
    await loadLists();
  }

  async function handleSelectImport(importId: string) {
    try {
      const detail = await getBankImport(importId);
      rememberImportLines(detail);
      setSelectedImport(detail);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to load import.");
    }
  }

  function confirmDeleteImport(launcher: HTMLElement, entry: BankImport) {
    confirm(launcher, {
      heading: "Delete bank import?",
      description: `Delete ${entry.filename} and its ${entry.line_count} bank lines from this account?`,
      primaryText: "Delete import",
      danger: true,
      onSubmit: async () => {
        await deleteBankImport(entry.id);
        setSelectedImport(null);
        setSuccess("Bank import deleted.");
        await loadLists();
        requestAnimationFrame(() => document.getElementById("bank-account-select")?.focus());
      },
    });
  }

  async function handleToggleExclusion(launcher: HTMLElement, line: BankImportLine) {
    if (changingExclusionId) return;
    const exclude = !line.excluded_at;
    setChangingExclusionId(line.id);
    setError(null);
    setSuccess(null);
    try {
      await setBankLineExclusion(line.import_id, line.id, exclude);
      setSuccess(exclude ? "Line excluded. Not a transaction of this account." : "Line restored.");
      await refreshAfterMutation(selectedImport?.id ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not update line.");
    } finally {
      setChangingExclusionId(null);
      requestAnimationFrame(() => {
        const target = launcher.isConnected ? launcher : document.getElementById("import-select");
        target?.focus();
      });
    }
  }

  function confirmUnmatch(launcher: HTMLElement, line: BankImportLine) {
    confirm(launcher, {
      heading: "Unmatch bank line?",
      description: unmatchDescription(line),
      primaryText: "Unmatch",
      danger: true,
      onSubmit: async () => {
        await unmatchBankLine(line.import_id, line.id);
        setError(null);
        setSuccess(`Unmatched ${line.description}.`);
        await refreshAfterMutation(line.import_id);
      },
    });
  }

  function openSplitModal(line: BankImportLine) {
    const amounts: Record<string, string> = {};
    for (const suggestion of line.document_suggestions ?? []) {
      amounts[suggestion.document_id] = "";
    }
    setSplitAmounts(amounts);
    setError(null);
    setSplitLineRow(line);
  }

  function confirmMatchDocument(launcher: HTMLElement, line: BankImportLine) {
    const suggestion = exactDocumentSuggestion(line);
    if (!suggestion) return;
    confirm(launcher, {
      heading: `Match to ${suggestion.document_number}?`,
      description: `Record a payment of ${formatZarAmount(line.amount_zar.replace(/^-/, ""))} against ${suggestion.document_number} for ${suggestion.contact_name} and reconcile this bank line.`,
      primaryText: "Record payment and match",
      onSubmit: () => handleMatchDocument(line, suggestion),
    });
  }

  async function handleMatchDocument(line: BankImportLine, suggestion: BankDocumentSuggestion) {
    const inFlight = matchingDocumentsRef.current;
    if (inFlight.has(line.id)) return;
    inFlight.add(line.id);
    setMatchingDocumentIds(new Set(inFlight));
    try {
      const importId = line.import_id ?? (await resolveImportId(line.id));
      if (!importId) throw new Error("That suggestion is no longer available.");

      setError(null);
      setSuccess(null);
      const target =
        suggestion.kind === "invoice"
          ? { invoice_id: suggestion.document_id }
          : { bill_id: suggestion.document_id };
      await matchBankDocument(importId, line.id, target);
      setSuccess(`Matched to ${suggestion.document_number}.`);
      try {
        await refreshAfterMutation(importId);
      } catch (err) {
        setError(err instanceof Error ? err.message : "Could not refresh bank reconciliation.");
      }
    } finally {
      inFlight.delete(line.id);
      setMatchingDocumentIds(new Set(inFlight));
    }
  }

  async function handleSplit() {
    if (!splitLineRow) {
      return;
    }
    const importId = splitLineRow.import_id ?? (await resolveImportId(splitLineRow.id));
    if (!importId) {
      setError("Could not find that bank line.");
      return;
    }
    const allocations = (splitLineRow.document_suggestions ?? [])
      .map((suggestion) => {
        const amount = (splitAmounts[suggestion.document_id] ?? "").trim();
        if (!amount) {
          return null;
        }
        return suggestion.kind === "invoice"
          ? { invoice_id: suggestion.document_id, amount }
          : { bill_id: suggestion.document_id, amount };
      })
      .filter((item): item is { invoice_id: string; amount: string } | { bill_id: string; amount: string } =>
        item !== null,
      );
    if (allocations.length < 2) {
      setError("Enter an amount on at least two documents.");
      return;
    }
    setSplitting(true);
    setError(null);
    try {
      await splitBankLine(importId, splitLineRow.id, allocations);
      setSplitLineRow(null);
      setSuccess("Bank line split across the documents.");
      await refreshAfterMutation(importId);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Split failed.");
    } finally {
      setSplitting(false);
    }
  }

  async function handlePreviewAutoMatch() {
    setAutoMatching(true);
    setError(null);
    setSuccess(null);
    setAutoSkipped([]);
    try {
      const preview = await previewAutoMatch(accountId || undefined);
      setAutoPreview(preview.matches);
      if (preview.matches.length === 0) {
        setSuccess("No exact reference matches to apply.");
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not preview auto-match.");
    } finally {
      setAutoMatching(false);
    }
  }

  async function handleConfirmAutoMatch() {
    if (!autoPreview || autoPreview.length === 0) {
      return;
    }
    setAutoMatching(true);
    setError(null);
    try {
      const result = await confirmAutoMatch(autoPreview);
      setAutoPreview(null);
      setAutoSkipped(result.skipped);
      setSuccess(
        result.applied.length
          ? `Auto-matched ${result.applied.length} line${result.applied.length === 1 ? "" : "s"}.`
          : null,
      );
      await refreshAfterMutation(selectedImport?.id ?? result.applied[0]?.import_id ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Auto-match failed.");
    } finally {
      setAutoMatching(false);
    }
  }

  async function handleMatch() {
    if (!matchLine || !canMatch) {
      return;
    }
    setMatching(true);
    setError(null);
    try {
      if (matchDocument) {
        const target = matchDocument.kind === "invoice"
          ? { invoice_id: matchDocument.document_id }
          : { bill_id: matchDocument.document_id };
        await matchBankDocument(matchLine.import_id, matchLine.id, {
          ...target,
          ...(needsDifferenceAccount ? { difference_account_id: differenceAccountId } : {}),
          ...(fxQuote?.partial ? { foreign_amount: foreignAmount.trim() } : {}),
        });
        setSuccess(`Matched to ${matchDocument.document_number}.`);
      } else {
        await matchBankLine(
          matchLine.import_id,
          matchLine.id,
          matchPaymentId ? { payment_id: matchPaymentId } : { journal_id: matchJournalId },
        );
        setSuccess(matchPaymentId ? "Payment matched and reconciled." : "Journal matched.");
      }
      setMatchLine(null);
      await refreshAfterMutation(matchLine.import_id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Match failed.");
    } finally {
      setMatching(false);
    }
  }

  function openMatchModal(line: BankImportLine) {
    setError(null);
    setMatchCandidates(null);
    setCandidateError(null);
    setSuggestedMatch({ paymentId: "", documentId: "" });
    setMatchPaymentId("");
    setMatchJournalId("");
    setMatchDocumentId("");
    setSettleInFull(false);
    setDifferenceAccountId("");
    setForeignAmount("");
    setMatchLine(line);
  }

  function openJournalModal(line: BankImportLine) {
    setError(null);
    setJournalAccountId("");
    setJournalMemo(line.description);
    setJournalLine(line);
  }

  async function handleCreateJournal() {
    if (!journalLine || !journalAccountId) return;
    setPostingJournal(true);
    setError(null);
    try {
      await createBankLineJournal(journalLine.import_id, journalLine.id, {
        account_id: journalAccountId,
        memo: journalMemo,
      });
      setSuccess("Journal posted and the line matched.");
      setJournalLine(null);
      await refreshAfterMutation(journalLine.import_id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not post the journal.");
    } finally {
      setPostingJournal(false);
    }
  }

  async function openApplyModal(line: BankImportLine) {
    if (!line.suggested_rule_id) {
      return;
    }
    const importId = await resolveImportId(line.id);
    if (!importId) {
      setError("Could not find the import for this line.");
      return;
    }
    setError(null);
    setApplyImportId(importId);
    setApplyLine(line);
  }

  async function handleApplyRule() {
    if (!applyImportId || !applyLine?.suggested_rule_id) {
      return;
    }
    setApplying(true);
    setError(null);
    try {
      await applyRule(applyImportId, applyLine.id, applyLine.suggested_rule_id);
      setSuccess(
        `Applied ${applyLine.suggested_rule_pattern ?? "rule"} and posted a journal.`,
      );
      const importId = applyImportId;
      setApplyImportId(null);
      setApplyLine(null);
      await refreshAfterMutation(importId);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Apply rule failed.");
    } finally {
      setApplying(false);
    }
  }

  async function openRecodeModal(line: BankImportLine) {
    const importId = await resolveImportId(line.id);
    if (!importId) {
      setError("Could not find the import for this line.");
      return;
    }
    setError(null);
    setRecodeImportId(importId);
    setRecodeLineRow(line);
    setRecodeAccountId("");
  }

  async function handleRecode() {
    if (!recodeImportId || !recodeLineRow || !recodeAccountId) {
      return;
    }
    setRecoding(true);
    setError(null);
    try {
      await recodeLine(recodeImportId, recodeLineRow.id, recodeAccountId);
      setSuccess("Line recoded.");
      const importId = recodeImportId;
      setRecodeImportId(null);
      setRecodeLineRow(null);
      setRecodeAccountId("");
      await refreshAfterMutation(importId);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Recode failed.");
    } finally {
      setRecoding(false);
    }
  }

  const matchDocument = matchCandidates?.documents?.find((document) => document.document_id === matchDocumentId) ?? null;
  const matchPlan = matchLine && matchDocument ? documentMatchPlan(matchLine, matchDocument) : null;
  const matchDirty = matchPaymentId !== suggestedMatch.paymentId || matchDocumentId !== suggestedMatch.documentId ||
    !!matchJournalId || settleInFull || !!differenceAccountId ||
    (matchPlan?.kind === "foreign" && foreignAmount !== (matchDocument?.outstanding_foreign ?? ""));
  const needsDifferenceAccount = matchPlan?.kind === "over" || (matchPlan?.kind === "part" && settleInFull);
  const fxQuote = matchLine && matchDocument && matchPlan?.kind === "foreign"
    ? foreignMatchQuote(matchLine, matchDocument, foreignAmount)
    : null;
  const canMatch =
    [matchPaymentId, matchJournalId, matchDocumentId].filter(Boolean).length === 1 &&
    (!needsDifferenceAccount || Boolean(differenceAccountId)) &&
    (matchPlan?.kind !== "foreign" || fxQuote !== null);

  const lineActions: LineActionsContext = {
    canMutate,
    matchingDocumentIds,
    changingExclusionId,
    onMatch: openMatchModal,
    onMatchDocument: confirmMatchDocument,
    onSplit: openSplitModal,
    onApply: (line) => void openApplyModal(line),
    onCreateJournal: openJournalModal,
    onRecode: (line) => void openRecodeModal(line),
    onUnmatch: confirmUnmatch,
    onToggleExclusion: (launcher, line) => void handleToggleExclusion(launcher, line),
  };

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <h1 className="cds--type-productive-heading-04">Bank reconciliation</h1>
        <p className="cds--type-body-01">
          Import a bank CSV against a recon account and match lines to a payment or a posted journal.
          Suggested bank rules apply with one confirm.
        </p>
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />
      {autoSkipped.length > 0 ? (
        <InlineNotification
          kind="warning"
          title="Auto-match skipped lines"
          onCloseButtonClick={() => setAutoSkipped([])}
          lowContrast
        >
          <ul className="cds--inline-notification__subtitle">
            {autoSkipped.map((reason, index) => <li key={index}>{reason}</li>)}
          </ul>
        </InlineNotification>
      ) : null}
      {success ? (
        <InlineNotification
          kind="success"
          title="Success"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
          lowContrast
        />
      ) : null}

      <Stack gap={3}>
        <Select
          id="bank-account-select"
          labelText="Recon account"
          helperText="Required for a new import. Unmatched queue and imports follow this account."
          value={accountId}
          onChange={(event) => setAccountId(event.target.value)}
        >
          {bankAccounts.length === 0 ? <SelectItem value="" text="No bank accounts" /> : null}
          {bankAccounts.map((account) => (
            <SelectItem key={account.id} value={account.id} text={accountLabel(account)} />
          ))}
        </Select>
        <Button
          kind="ghost"
          size="sm"
          disabled={!accountId}
          onClick={() => { setError(null); setRulesOpen(true); }}
        >
          Rules
        </Button>
      </Stack>

      {unmatchedCounts.length > 0 ? (
        <div>
          <p className="cds--label">Unmatched by account</p>
          <Stack gap={2} orientation="horizontal">
            {unmatchedCounts.map((row) => (
              <Tag key={row.account_id} type={row.unmatched_count > 0 ? "red" : "gray"}>
                {row.account_code} {row.account_name}: {row.unmatched_count}
              </Tag>
            ))}
          </Stack>
        </div>
      ) : null}

      {statement?.accountId === accountId ? (
        <StatementBalance comparison={statement.comparison} error={statement.error} />
      ) : null}

      {canMutate ? (
        <Button ref={uploadLauncher} disabled={!accountId} onClick={() => setUploadOpen(true)}>
          Upload bank CSV
        </Button>
      ) : null}

      <UnmatchedTable
        {...unmatchedQueueStatus(
          filteredImports.length > 0,
          filteredImports.some((entry) => (entry.excluded_count ?? 0) > 0),
          queueError,
        )}
        rows={queueLoading || queueError ? undefined : unmatchedLines}
        loading={queueLoading}
        onRetry={() => {
          if (listError) {
            void loadLists();
          } else {
            setQueue(null);
            setQueueRetry((value) => value + 1);
          }
        }}
        context={lineActions}
        headerActions={
          canMutate ? (
            <Button
              kind="tertiary"
              size="sm"
              disabled={queueLoading || Boolean(queueError) || autoMatching || unmatchedLines.length === 0}
              onClick={() => void handlePreviewAutoMatch()}
            >
              {autoMatching ? "Checking…" : "Auto-match exact references"}
            </Button>
          ) : null
        }
      />

      {loading ? (
        <PageLoading kind="form" label="Loading imports…" fields={["Import"]} />
      ) : filteredImports.length === 0 ? (
        <InlineNotification
          kind="info"
          title="No imports"
          subtitle="Upload a bank CSV against this account to begin reconciliation."
          hideCloseButton
          lowContrast
        />
      ) : (
        <Stack gap={3}>
          <Select
            id="import-select"
            labelText="Import"
            value={selectedImport?.id ?? ""}
            onChange={(event) => void handleSelectImport(event.target.value)}
          >
            {filteredImports.map((entry) => (
              <SelectItem
                key={entry.id}
                value={entry.id}
                text={`${entry.filename} (${entry.matched_count}/${entry.line_count} matched${entry.excluded_count ? `, ${entry.excluded_count} excluded` : ""})`}
              />
            ))}
          </Select>
          {canMutate && selectedImport?.account_id === accountId ? (
            <Stack gap={3} orientation="horizontal">
              <Button
                ref={editClosingLauncher}
                kind="tertiary"
                size="sm"
                onClick={() => {
                  const closing = {
                    closing_balance_zar: selectedImport.closing_balance_zar ?? null,
                    closing_date: selectedImport.closing_date ?? null,
                  };
                  setInitialClosing(closing);
                  setEditClosing(closing);
                }}
              >
                Edit closing balance
              </Button>
              <Button
                kind="danger--tertiary"
                size="sm"
                onClick={(event) => confirmDeleteImport(event.currentTarget, selectedImport)}
              >
                Delete import
              </Button>
            </Stack>
          ) : null}
        </Stack>
      )}

      {selectedImport || loading ? (
        <ImportLinesTable
          rows={loading ? undefined : selectedImport?.lines}
          loading={loading}
          context={lineActions}
          summary={
            selectedImport ? (
              <p className="cds--type-helper-text-01">
                {selectedImport.filename} — {selectedImport.account_code} {selectedImport.account_name}
              </p>
            ) : null
          }
        />
      ) : null}

      <ActionModal
        open={uploadOpen}
        draftDirty={files.length > 0 || uploadClosing.closing_balance_zar !== null || uploadClosing.closing_date !== null}
        heading="Upload bank CSV"
        primaryText="Import CSV"
        primaryDisabled={files.length === 0 || !accountId ||
          (uploadClosing.closing_balance_zar === null) !== (uploadClosing.closing_date === null)}
        launcherButtonRef={uploadLauncher}
        onClose={closeUpload}
        onSubmit={handleUpload}
      >
        <p>Use Date, Description, and Amount (or Debit and Credit) columns.</p>
        <FileUploaderDropContainer
          accept={[".csv", "text/csv"]}
          labelText="Drag and drop a CSV here or click to upload"
          multiple={false}
          onAddFiles={(_, { addedFiles }) => setFiles(addedFiles)}
        />
        {files.map((file) => (
          <FileUploaderItem
            key={file.name}
            name={file.name}
            status="complete"
            onDelete={() => setFiles([])}
          />
        ))}
        <StatementClosingFields id="upload-closing" value={uploadClosing} onChange={setUploadClosing} />
      </ActionModal>

      <ActionModal
        open={editClosing !== null}
        draftDirty={editClosing !== null && (editClosing.closing_balance_zar !== initialClosing.closing_balance_zar ||
          editClosing.closing_date !== initialClosing.closing_date)}
        heading="Edit closing balance"
        primaryText="Save closing balance"
        primaryDisabled={!editClosing ||
          (editClosing.closing_balance_zar === null) !== (editClosing.closing_date === null)}
        launcherButtonRef={editClosingLauncher}
        onClose={() => setEditClosing(null)}
        onSubmit={handleSaveClosing}
      >
        <StatementClosingFields id="edit-closing" value={editClosing ?? EMPTY_CLOSING} onChange={setEditClosing} />
      </ActionModal>

      <BankRulesModal
        open={rulesOpen}
        canMutate={canMutate}
        bankAccountId={accountId}
        accounts={accounts}
        onClose={() => setRulesOpen(false)}
        onChanged={() => void refreshAfterMutation(selectedImport?.id ?? null)}
      />

      <Modal
        open={applyLine !== null}
        modalHeading="Apply bank rule"
        primaryButtonText={applying ? "Applying…" : "Apply"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={applying || !applyLine?.suggested_rule_id}
        onRequestClose={() => {
          setApplyImportId(null);
          setApplyLine(null);
        }}
        onRequestSubmit={() => void handleApplyRule()}
      >
        <p className="cds--type-body-01">
          Apply {applyLine?.suggested_rule_pattern ?? "this rule"}
          {applyLine?.suggested_account_code
            ? ` → ${applyLine.suggested_account_code} ${applyLine.suggested_account_name ?? ""}`.trimEnd()
            : ""}
          ? This posts a journal and matches the line.
        </p>
      </Modal>

      <Modal
        open={recodeLineRow !== null}
        modalHeading="Recode line"
        primaryButtonText={recoding ? "Recoding…" : "Recode"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!recodeAccountId || recoding}
        onRequestClose={() => {
          setRecodeImportId(null);
          setRecodeLineRow(null);
          setRecodeAccountId("");
        }}
        onRequestSubmit={() => void handleRecode()}
      >
        <Select
          id="recode-account-select"
          labelText="Target account"
          helperText="Changes the non-bank side of the matched journal. The change is recorded in Books history."
          value={recodeAccountId}
          onChange={(event) => setRecodeAccountId(event.target.value)}
        >
          <SelectItem value="" text="Select account" />
          {recodeAccounts.map((account) => (
            <SelectItem key={account.id} value={account.id} text={accountLabel(account)} />
          ))}
        </Select>
      </Modal>

      <GuardedDraftModal
        open={journalLine !== null}
        dirty={!!journalLine && (journalMemo !== journalLine.description || !!journalAccountId)}
        busy={postingJournal}
        modalHeading="Create journal"
        primaryButtonText={postingJournal ? "Posting…" : "Post and match"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!journalAccountId || postingJournal}
        onRequestClose={() => setJournalLine(null)}
        onRequestSubmit={() => void handleCreateJournal()}
      >
        <Stack gap={4}>
          <p className="cds--type-body-01">
            {journalLine
              ? `Posts ${formatZarAmount(journalLine.amount_zar)} on ${formatDate(journalLine.transaction_date)} against one account and matches the line. For a bank fee, interest or anything with no invoice or bill.`
              : null}
          </p>
          <Select
            id="journal-account-select"
            labelText="Account"
            value={journalAccountId}
            onChange={(event) => setJournalAccountId(event.target.value)}
          >
            <SelectItem value="" text="Select account" />
            {recodeAccounts.map((account) => (
              <SelectItem key={account.id} value={account.id} text={accountLabel(account)} />
            ))}
          </Select>
          <TextInput
            id="journal-memo"
            labelText="Memo"
            maxLength={512}
            value={journalMemo}
            onChange={(event) => setJournalMemo(event.target.value)}
          />
        </Stack>
      </GuardedDraftModal>

      <GuardedDraftModal
        open={matchLine !== null}
        dirty={matchDirty}
        busy={matching}
        modalHeading="Match line"
        primaryButtonText={matching ? "Matching…" : "Match"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!matchCandidates || !canMatch || matching}
        onRequestClose={() => setMatchLine(null)}
        onRequestSubmit={() => void handleMatch()}
      >
        {candidateError ? (
          <InlineNotification
            kind="error"
            title="Could not load matches"
            subtitle={candidateError}
            hideCloseButton
          />
        ) : !matchCandidates ? (
          <PageLoading kind="status" label="Finding matches…" />
        ) : matchCandidates.payments.length === 0 && matchCandidates.journals.length === 0 &&
          (matchCandidates.documents?.length ?? 0) === 0 ? (
          <p>No payments, journals or open documents for this bank line. Use Create journal for a fee or interest.</p>
        ) : (
          <Stack gap={4}>
            <Select
              id="payment-select"
              labelText="Payment"
              value={matchPaymentId}
              disabled={matching || matchCandidates.payments.length === 0}
              onChange={(event) => {
                const value = event.target.value;
                setMatchPaymentId(value);
                if (value) {
                  setMatchJournalId("");
                  setMatchDocumentId("");
                }
              }}
            >
              <SelectItem
                value=""
                text={matchCandidates.payments.length ? "Select payment" : "No matching payments"}
              />
              {matchCandidates.payments.map((payment) => (
                <SelectItem
                  key={payment.id}
                  value={payment.id}
                  text={`${payment.number} — ${formatZarAmount(payment.amount_zar)} on ${payment.posted_on}`}
                />
              ))}
            </Select>
            <Select
              id="journal-select"
              labelText="Journal"
              value={matchJournalId}
              disabled={matching || matchCandidates.journals.length === 0}
              onChange={(event) => {
                const value = event.target.value;
                setMatchJournalId(value);
                if (value) {
                  setMatchPaymentId("");
                  setMatchDocumentId("");
                }
              }}
            >
              <SelectItem
                value=""
                text={matchCandidates.journals.length ? "Select posted journal" : "No matching journals"}
              />
              {matchCandidates.journals.map((journal) => (
                <SelectItem
                  key={journal.id}
                  value={journal.id}
                  text={`${journal.number ?? journal.description ?? journal.id.slice(0, 8)} — ${formatZarAmount(journal.amount_zar)} on ${journal.posted_on}`}
                />
              ))}
            </Select>
            <Select
              id="document-select"
              labelText={matchLine && Number(matchLine.amount_zar) < 0 ? "Bill" : "Invoice"}
              helperText="Records a payment against the document and reconciles this line."
              value={matchDocumentId}
              disabled={matching || (matchCandidates.documents?.length ?? 0) === 0}
              onChange={(event) => {
                const value = event.target.value;
                setMatchDocumentId(value);
                setSettleInFull(false);
                setDifferenceAccountId("");
                setForeignAmount(
                  matchCandidates.documents?.find((document) => document.document_id === value)?.outstanding_foreign ?? "",
                );
                if (value) {
                  setMatchPaymentId("");
                  setMatchJournalId("");
                }
              }}
            >
              <SelectItem
                value=""
                text={matchCandidates.documents?.length ? "Select document" : "No open documents"}
              />
              {(matchCandidates.documents ?? []).map((document) => (
                <SelectItem
                  key={document.document_id}
                  value={document.document_id}
                  text={`${document.document_number} · ${document.contact_name} · owing ${formatZarAmount(document.outstanding_zar)}`}
                />
              ))}
            </Select>
            {matchLine && matchDocument && matchPlan ? (
              <Stack gap={3}>
                {matchPlan.kind === "exact" ? (
                  <p className="cds--helper-text">Settles {matchDocument.document_number} in full.</p>
                ) : matchPlan.kind === "part" ? (
                  <>
                    <p className="cds--helper-text">
                      Part-payment of {formatZarAmount(matchLine.amount_zar.replace(/^-/, ""))}.{" "}
                      {formatZarAmount(matchPlan.remaining)} stays owing on {matchDocument.document_number}.
                    </p>
                    <Checkbox
                      id="settle-in-full"
                      labelText={`Settle ${matchDocument.document_number} in full and post the ${formatZarAmount(matchPlan.remaining)} difference to an account`}
                      checked={settleInFull}
                      onChange={(_, { checked }) => setSettleInFull(checked)}
                    />
                  </>
                ) : matchPlan.kind === "over" ? (
                  <p className="cds--helper-text">
                    The bank line is {formatZarAmount(matchPlan.difference)} more than {matchDocument.document_number} owes.
                    Post the difference to an account, or use Split to pay several documents.
                  </p>
                ) : (
                  <>
                    <TextInput
                      id="foreign-amount"
                      labelText={`${matchDocument.currency} this line pays`}
                      helperText={`${matchDocument.currency} ${matchDocument.outstanding_foreign ?? ""} still owing. Lower it for a part-payment.`}
                      value={foreignAmount}
                      invalid={fxQuote === null}
                      invalidText={`Enter an amount above 0 and at most ${matchDocument.outstanding_foreign ?? ""}.`}
                      onChange={(event) => setForeignAmount(event.target.value)}
                    />
                    {fxQuote ? (
                      <dl className="cds--type-body-01">
                        <dt className="cds--label">Bill rate</dt>
                        <dd>R {fxQuote.billRate} per {matchDocument.currency}</dd>
                        <dt className="cds--label">Rate on the statement</dt>
                        <dd>R {fxQuote.statementRate} per {matchDocument.currency}</dd>
                        <dt className="cds--label">Exchange {fxQuote.partial ? "gain or loss (estimate)" : "gain or loss"}</dt>
                        <dd>{formatFxGainLoss(fxQuote.gainLoss)}, posted to 6100 Foreign exchange</dd>
                      </dl>
                    ) : null}
                  </>
                )}
                {needsDifferenceAccount ? (
                  <Select
                    id="difference-account-select"
                    labelText="Difference account"
                    helperText="For example bank charges. Posted in the same entry as the payment."
                    value={differenceAccountId}
                    onChange={(event) => setDifferenceAccountId(event.target.value)}
                  >
                    <SelectItem value="" text="Select account" />
                    {recodeAccounts.map((account) => (
                      <SelectItem key={account.id} value={account.id} text={accountLabel(account)} />
                    ))}
                  </Select>
                ) : null}
              </Stack>
            ) : null}
          </Stack>
        )}
      </GuardedDraftModal>

      <GuardedDraftModal
        open={splitLineRow !== null}
        dirty={Object.values(splitAmounts).some(Boolean)}
        busy={splitting}
        modalHeading={splitLineRow ? `Split ${formatZarAmount(splitLineRow.amount_zar)}` : "Split"}
        primaryButtonText={splitting ? "Splitting…" : "Split and reconcile"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={splitting}
        onRequestClose={() => setSplitLineRow(null)}
        onRequestSubmit={() => void handleSplit()}
      >
        <Stack gap={4}>
          <p className="cds--helper-text">
            Amounts must add up to the bank line. Leave a document blank to leave it out.
            {splitLineRow
              ? ` Left to allocate: ${formatZarAmount(splitLeftToAllocate(splitLineRow, Object.values(splitAmounts)))}.`
              : ""}
          </p>
          {(splitLineRow?.document_suggestions ?? []).map((suggestion) => (
            <TextInput
              key={suggestion.document_id}
              id={`split-${suggestion.document_id}`}
              labelText={`${suggestion.document_number} · ${suggestion.contact_name} · owing ${formatZarAmount(suggestion.outstanding_zar)}`}
              value={splitAmounts[suggestion.document_id] ?? ""}
              onChange={(event) =>
                setSplitAmounts((current) => ({
                  ...current,
                  [suggestion.document_id]: event.target.value,
                }))
              }
            />
          ))}
        </Stack>
      </GuardedDraftModal>

      <Modal
        open={autoPreview !== null && autoPreview.length > 0}
        modalHeading="Confirm auto-match"
        primaryButtonText={autoMatching ? "Matching…" : "Apply these matches"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={autoMatching}
        onRequestClose={() => setAutoPreview(null)}
        onRequestSubmit={() => void handleConfirmAutoMatch()}
      >
        <Stack gap={3}>
          <p className="cds--helper-text">
            Review the exact amount and reference matches before applying them.
          </p>
          {(autoPreview ?? []).map((item) => (
            <p key={item.line_id}>
              {item.description} · {formatZarAmount(item.amount_zar)} →{" "}
              {item.kind === "payment" ? "Use existing payment" : "Create payment for"}{" "}
              {item.document_number} ({item.confidence}%, {item.reason})
            </p>
          ))}
        </Stack>
      </Modal>
    </Stack>
  );
}
