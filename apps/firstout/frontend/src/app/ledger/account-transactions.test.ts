import { describe, expect, it } from "vitest";
import { matchingTransactions, transactionsCsv, type TransactionRow } from "./account-transactions";

function row(seq: number, patch: Partial<TransactionRow>): TransactionRow {
  return {
    seq,
    line_id: patch.line_id ?? "line-" + seq,
    entry_id: "entry-" + seq,
    entry_date: "2026-09-01",
    journal_number: "JE-000" + seq,
    document_type: "manual",
    document_id: "doc-" + seq,
    document_number: "JE-000" + seq,
    source: "manual",
    party: null,
    memo: "Entry " + seq,
    status: "posted",
    debit_zar: "10.00",
    credit_zar: "0.00",
    balance_zar: String(10 * (seq + 1)) + ".00",
    reconciled: false,
    ...patch,
  };
}
// Same date, line ids that sort the other way: posting order must still win.
const ROWS = [
  row(0, { line_id: "z", memo: "Rent" }),
  row(1, { line_id: "m", memo: "=HYPERLINK(1)", document_type: "invoice", party: "@Client" }),
  row(2, { line_id: "a", memo: "Wages", debit_zar: "0.00", credit_zar: "5.00", balance_zar: "-5.00" }),
];

describe("Account transactions", () => {
  it("keeps posting order by default, whatever the ids", () => {
    expect(matchingTransactions(ROWS, new URLSearchParams(), false).map((r) => r.memo)).toEqual([
      "Rent",
      "=HYPERLINK(1)",
      "Wages",
    ]);
  });
  it("copies what the table shows: search and the Source filter", () => {
    expect(matchingTransactions(ROWS, new URLSearchParams("transactions.q=wages"), false)).toHaveLength(1);
    const filters = JSON.stringify([{ field: "document_type", operator: "eq", value: "invoice" }]);
    const invoices = matchingTransactions(
      ROWS,
      new URLSearchParams({ "transactions.filters": filters }),
      false,
    );
    expect(invoices.map((r) => r.party)).toEqual(["@Client"]);
  });
  it("writes safe CSV cells and keeps amounts as numbers", () => {
    const csv = transactionsCsv(ROWS, true).split("\n");
    expect(csv[0]).toContain('"Reconciled"');
    expect(csv[2]).toContain('"\'=HYPERLINK(1)"');
    expect(csv[2]).toContain('"\'@Client"');
    expect(csv[3]).toContain('"-5.00"');
  });
});
