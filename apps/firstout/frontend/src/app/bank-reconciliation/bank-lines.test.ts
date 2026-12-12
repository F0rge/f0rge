import { expect, it } from "vitest";

import type { BankImportLine } from "@/lib/api";
import { bankCodingAccounts, bankLineValue, lineStatusKind, unmatchDescription, unmatchedQueueStatus } from "./bank-lines";

const line = (patch: Partial<BankImportLine>) => ({
  id: "l", import_id: "i", transaction_date: "2026-12-01", description: "Deposit", reference: null, amount_zar: "100.00",
  matched_payment_id: null, matched_journal_id: null, matched_payment_number: null, matched_journal_number: null,
  suggested_payment_id: null, suggested_payment_number: null, suggested_payment_exact: false, needs_payment_review: false,
  suggested_rule_id: null, suggested_rule_pattern: null, suggested_account_code: null, suggested_account_name: null,
  document_suggestions: [], allocations: [], ...patch,
}) as BankImportLine;

it("groups a line's status for the Status quick filter", () => {
  expect(lineStatusKind(line({ matched_journal_id: "j" }))).toBe("matched");
  expect(lineStatusKind(line({ matched_payment_id: "p", suggested_payment_number: "PAY-1" }))).toBe("matched");
  expect(lineStatusKind(line({ suggested_rule_pattern: "FNB" }))).toBe("suggested");
  expect(lineStatusKind(line({ suggested_payment_number: "PAY-1" }))).toBe("suggested");
  expect(lineStatusKind(line({}))).toBe("unmatched");
});

it("reads derived fields and leaves the rest to the row", () => {
  expect(bankLineValue(line({}), "suggestion")).toBeNull();
  expect(bankLineValue(line({ suggested_payment_number: "PAY-1" }), "suggestion")).toBe("Possible payment PAY-1 · amount and date");
  expect(bankLineValue(line({ matched_journal_id: "j", matched_journal_number: "JNL-9" }), "status_text")).toBe("Matched JNL-9");
  expect(bankLineValue(line({}), "amount_zar")).toBe("100.00");
});

it("keeps excluded lines visible under their own status filter", () => {
  const excluded = line({ excluded_at: "2026-12-01T10:00:00Z" });
  expect(lineStatusKind(excluded)).toBe("excluded");
  expect(bankLineValue(excluded, "status_text")).toBe("Excluded");
});

it("reports a failed queue request without claiming reconciliation is complete", () => {
  const error = new Error("Could not load bank lines.");
  expect(unmatchedQueueStatus(true, false, error)).toEqual({ error });
  expect(unmatchedQueueStatus(false, false, error)).toEqual({ error });
});

it("distinguishes accounts awaiting a statement from fully matched accounts", () => {
  expect(unmatchedQueueStatus(false, false, null).empty?.title).toBe("No statement imported yet");
  expect(unmatchedQueueStatus(true, false, null).empty?.title).toBe("All lines matched");
});

it("does not describe excluded lines as matched", () => {
  expect(unmatchedQueueStatus(true, true, null).empty?.title).toBe("No unmatched lines");
});

it("never offers a control account for bank coding and says why a rule stopped", () => {
  const accounts = [
    { id: "bank", code: "1100" }, { id: "ar", code: "1200" }, { id: "ap", code: "2100" },
    { id: "vat", code: "2200" }, { id: "fee", code: "6200" }, { id: "old", code: "6300", is_archived: true },
  ];
  expect(bankCodingAccounts(accounts, "bank").map((account) => account.code)).toEqual(["6200"]);
  const stopped = line({
    suggested_rule_id: "r", suggested_rule_pattern: "SUPPLIER X", suggested_account_code: "2100",
    suggested_account_name: "Accounts payable",
    suggested_rule_blocked: "2100 Accounts payable is a control account. Use Match to settle an invoice or bill.",
  });
  expect(bankLineValue(stopped, "suggestion")).toBe(
    "SUPPLIER X → 2100 Accounts payable · Rule stopped: 2100 Accounts payable is a control account. Use Match to settle an invoice or bill.",
  );
});

it("says what Unmatch voids and what it keeps", () => {
  const allocation = (document_number: string) => ({ payment_id: document_number, payment_number: null, amount_zar: "1.00", document_number });
  expect(unmatchDescription(line({
    matched_payment_id: "p", matched_payment_number: "PAY-0007", match_created: true,
    allocations: [allocation("INV-0001"), allocation("INV-0002")],
  }))).toBe("The payments this match recorded against INV-0001, INV-0002 are voided, so they are owing again. The line goes back to the unmatched queue.");
  expect(unmatchDescription(line({ matched_payment_id: "p", matched_payment_number: "PAY-0007" }))).toBe(
    "Payment PAY-0007 existed before this match. It is kept and marked unreconciled; void it on Payments if it was wrong. The line goes back to the unmatched queue.",
  );
  expect(unmatchDescription(line({ matched_journal_id: "j", matched_journal_number: "JE-0003", match_created: true }))).toBe(
    "JE-0003, posted from this bank line, is voided. The line goes back to the unmatched queue.",
  );
});
