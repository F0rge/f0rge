import type { BankDocumentSuggestion, BankImportLine } from "@/lib/api";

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
  return dest ? `${pattern} → ${dest}` : pattern;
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

