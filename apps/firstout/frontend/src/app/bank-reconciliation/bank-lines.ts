import type { BankDocumentSuggestion, BankImportLine } from "@/lib/api";

/** Receivables, payables and VAT: invoices, bills and returns own them, so bank coding never
 * posts to them (the server refuses them too). */
export const CONTROL_ACCOUNT_CODES: ReadonlySet<string> = new Set(["1200", "2100", "2200"]);

/** Accounts a bank line may be coded to: open, not this bank account, not a control account. */
export function bankCodingAccounts<T extends { id: string; code: string; is_archived?: boolean | null }>(
  accounts: readonly T[], bankAccountId: string,
): T[] {
  return accounts
    .filter((account) => !account.is_archived && account.id !== bankAccountId && !CONTROL_ACCOUNT_CODES.has(account.code))
    .sort((left, right) => left.code.localeCompare(right.code));
}

export function isLineMatched(line: BankImportLine): boolean {
  return Boolean(line.matched_payment_id || line.matched_journal_id);
}

export function unmatchedQueueStatus(
  hasImports: boolean, hasExcludedLines: boolean, error: Error | null,
) {
  if (error) return { error };
  if (!hasImports) {
    return { empty: { title: "No statement imported yet", description: "Upload a bank CSV to start reconciliation." } };
  }
  if (hasExcludedLines) {
    return { empty: { title: "No unmatched lines", description: "Excluded lines are still visible in their imports." } };
  }
  return { empty: { title: "All lines matched", description: "No unmatched lines for this account." } };
}

export const STATUS_KINDS = [
  { value: "matched", label: "Matched" },
  { value: "suggested", label: "Suggested" },
  { value: "unmatched", label: "Unmatched" },
  { value: "excluded", label: "Excluded" },
] as const;

/** The Status quick filter: what `lineStatus` says, without the numbers. */
export function lineStatusKind(line: BankImportLine): (typeof STATUS_KINDS)[number]["value"] {
  if (isLineMatched(line)) return "matched";
  if (line.excluded_at) return "excluded";
  return line.suggested_payment_number || line.suggested_rule_pattern ? "suggested" : "unmatched";
}

export function lineStatus(line: BankImportLine): string {
  if (line.matched_payment_id) {
    return `Matched ${line.matched_payment_number ?? ""}`.trim();
  }
  if (line.matched_journal_id) {
    const number = line.matched_journal_number;
    return number ? `Matched ${number}` : "Matched journal";
  }
  if (line.excluded_at) return "Excluded";
  if (line.suggested_payment_number) {
    return `Suggested ${line.suggested_payment_number}`;
  }
  if (line.suggested_rule_pattern) {
    const dest = [line.suggested_account_code, line.suggested_account_name]
      .filter(Boolean)
      .join(" ");
    return dest
      ? `Suggested ${line.suggested_rule_pattern} → ${dest}`
      : `Suggested ${line.suggested_rule_pattern}`;
  }
  return "Unmatched";
}

function topDocumentSuggestion(line: BankImportLine): BankDocumentSuggestion | null {
  return line.document_suggestions?.[0] ?? null;
}

export function exactDocumentSuggestion(line: BankImportLine): BankDocumentSuggestion | null {
  if (line.suggested_payment_exact || line.needs_payment_review) {
    return null;
  }
  return line.document_suggestions?.find((suggestion) => suggestion.auto_match) ?? null;
}

export function lineSuggestion(line: BankImportLine): string {
  if (line.suggested_payment_exact && line.suggested_payment_number) {
    return `Existing payment ${line.suggested_payment_number} · exact number and amount`;
  }
  if (line.needs_payment_review) {
    return line.suggested_payment_number
      ? `Review nearby payment ${line.suggested_payment_number} before posting`
      : "Review nearby payments before posting";
  }
  const exact = exactDocumentSuggestion(line);
  if (exact) {
    return `${exact.document_number} · ${exact.confidence}% · ${exact.reason}`;
  }
  if (line.suggested_payment_number) {
    return `Possible payment ${line.suggested_payment_number} · amount and date`;
  }
  if (line.suggested_rule_id) {
    return ruleSuggestion(line);
  }
  const top = topDocumentSuggestion(line);
  return top ? `Possible ${top.document_number} · ${top.confidence}% · ${top.reason}` : "—";
}

function ruleSuggestion(line: BankImportLine): string {
  if (!line.suggested_rule_id) {
    return "—";
  }
  const dest = [line.suggested_account_code, line.suggested_account_name]
    .filter(Boolean)
    .join(" ");
  const pattern = line.suggested_rule_pattern ?? "rule";
  const rule = dest ? `${pattern} → ${dest}` : pattern;
  return line.suggested_rule_blocked ? `${rule} · Rule stopped: ${line.suggested_rule_blocked}` : rule;
}

/** Reads the derived Suggestion and Status fields for search, filters and sorting. */
export function bankLineValue(line: BankImportLine, field: string): unknown {
  if (field === "suggestion") {
    const suggestion = lineSuggestion(line);
    return suggestion === "—" ? null : suggestion;
  }
  if (field === "status") return lineStatusKind(line);
  if (field === "status_text") return lineStatus(line);
  return line[field as keyof BankImportLine];
}


/** What Unmatch will do to the books, said before the user confirms. */
export function unmatchDescription(line: BankImportLine): string {
  const back = "The line goes back to the unmatched queue.";
  if (line.matched_payment_id && line.match_created) {
    const documents = (line.allocations ?? []).map((allocation) => allocation.document_number).filter(Boolean);
    const many = documents.length > 1;
    return `The payment${many ? "s" : ""} this match recorded against ${documents.join(", ")} ${many ? "are" : "is"} voided, so ${many ? "they are" : "it is"} owing again. ${back}`;
  }
  if (line.matched_payment_id) {
    return `Payment ${line.matched_payment_number ?? ""} existed before this match. It is kept and marked unreconciled; void it on Payments if it was wrong. ${back}`;
  }
  const journal = line.matched_journal_number ?? "the journal";
  return line.match_created
    ? `${journal}, posted from this bank line, is voided. ${back}`
    : `${journal} existed before this match and is kept. ${back}`;
}

const toCents = (value: string) => Math.round(Number(value) * 100);
const fromCents = (cents: number) => (cents / 100).toFixed(2);

export type DocumentMatchPlan =
  | { kind: "exact" }
  /** The line pays part of the document; `remaining` stays owing unless settled in full. */
  | { kind: "part"; remaining: string }
  /** The line is more than the document owes: post `difference` to an account, or Split. */
  | { kind: "over"; difference: string }
  | { kind: "foreign" };

export function documentMatchPlan(
  line: Pick<BankImportLine, "amount_zar">,
  document: Pick<BankDocumentSuggestion, "outstanding_zar" | "currency">,
): DocumentMatchPlan {
  if (document.currency && document.currency !== "ZAR") return { kind: "foreign" };
  const bank = Math.abs(toCents(line.amount_zar));
  const owing = toCents(document.outstanding_zar);
  if (bank === owing) return { kind: "exact" };
  return bank < owing
    ? { kind: "part", remaining: fromCents(owing - bank) }
    : { kind: "over", difference: fromCents(bank - owing) };
}

/** What a split still has to place: the bank line less the amounts typed so far. */
export function splitLeftToAllocate(line: Pick<BankImportLine, "amount_zar">, amounts: readonly string[]): string {
  const typed = amounts.reduce((total, value) => total + (value.trim() ? toCents(value) : 0), 0);
  return fromCents(Math.abs(toCents(line.amount_zar)) - typed);
}

/** A foreign bill matched to a rand bank line: the rates and the FX gain (positive) or loss.
 * The server books it the same way; a part-payment's rand cleared is proportional (estimate). */
export function foreignMatchQuote(
  line: Pick<BankImportLine, "amount_zar">,
  document: Pick<BankDocumentSuggestion, "outstanding_zar" | "outstanding_foreign" | "fx_to_zar">,
  foreignAmount: string,
): { billRate: string; statementRate: string; gainLoss: string; partial: boolean } | null {
  const amount = toCents(foreignAmount);
  const owingForeign = toCents(document.outstanding_foreign ?? "0");
  if (!(amount > 0) || amount > owingForeign) return null;
  const bank = Math.abs(toCents(line.amount_zar));
  const partial = amount !== owingForeign;
  const cleared = partial
    ? Math.round((toCents(document.outstanding_zar) * amount) / owingForeign)
    : toCents(document.outstanding_zar);
  return {
    billRate: Number(document.fx_to_zar ?? 0).toFixed(4),
    statementRate: (bank / amount).toFixed(4),
    gainLoss: fromCents(cleared - bank),
    partial,
  };
}

/** Split pays several documents from one line: offered when a suggested document owes less
 * than the line and there is more than one to choose from. */
export function offersSplit(line: Pick<BankImportLine, "amount_zar" | "document_suggestions">): boolean {
  const suggestions = line.document_suggestions ?? [];
  const bank = Math.abs(toCents(line.amount_zar));
  return suggestions.length > 1 && suggestions.some((item) => toCents(item.outstanding_zar) < bank);
}
