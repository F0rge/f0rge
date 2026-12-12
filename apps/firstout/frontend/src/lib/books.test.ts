import { describe, expect, it } from "vitest";
import { blankLine, journalCents, journalPayload, selectJournalAccount } from "./journal-lines";
import {
  booksHref,
  booksPeriod,
  financialYear,
  legacyBooksUrl,
  lockState,
  statementTabs,
  vatRange,
} from "./books-period";
import { change, percent, sum, categoryMargins, naturalBalance } from "./books-maths";
import type { BooksPeriod, Vat201Period } from "./api";

describe("Journal lines", () => {
  it.each([
    ["1 200,50", 120050],
    ["1,200.50", 120050],
    ["R1200", 120000],
    ["1,000.00", 100000],
    ["R 1 200.50", 120050],
    ["", 0],
  ] as const)("reads %s in cents", (text, cents) => expect(journalCents(text)).toBe(cents));
  it.each(["R", "x", "-200", "1,00.00", "12.123", "0x20", "1e4"])(
    "rejects %s instead of counting zero",
    (text) => expect(journalCents(text)).toBeNull(),
  );
  it("defaults the VAT split when selecting an account and allows opting out", () => {
    const rent = {
      ...blankLine(1),
      debit: "115",
      ...selectJournalAccount({ id: "rent", tax_treatment: "vat15" }),
    };
    const bank = {
      ...blankLine(2),
      credit: "115",
      ...selectJournalAccount({ id: "bank", tax_treatment: "none" }),
    };
    expect(journalPayload([rent, bank], "0.15", "control").lines).toContainEqual({
      account_id: "control",
      debit_zar: "15.00",
    });
    expect(journalPayload([{ ...rent, vat: false }, bank], "0.15", "control").lines).toHaveLength(2);
    expect(selectJournalAccount(null)).toEqual({ account: "", vat: false });
  });
  const lines = [
    { ...blankLine(1), account: "rent", debit: "4 600,00", vat: true },
    { ...blankLine(2), account: "bank", credit: "R4600" },
  ];
  it("posts both sides in cents, including the split to VAT control", () => {
    expect(journalPayload(lines, "0.1500", "control")).toEqual({
      debit: 460000,
      credit: 460000,
      valid: true,
      balanced: true,
      lines: [
        { account_id: "rent", debit_zar: "4000.00" },
        { account_id: "control", debit_zar: "600.00" },
        { account_id: "bank", credit_zar: "4600.00" },
      ],
    });
    expect(journalPayload(lines, "0.1500").valid).toBe(false);
    expect(journalPayload([...lines, { ...blankLine(3), debit: "oops" }], "0.15", "control").valid).toBe(
      false,
    );
    expect(journalPayload([{ ...lines[0], credit: "5" }, lines[1]], "0.15", "control").valid).toBe(false);
  });
  it("uses the supplied team rate and rounds only the net portion", () => {
    const reversed = [
      { ...lines[0], vat: false, debit: "1.05" },
      { ...lines[1], vat: true, credit: "1.05" },
    ];
    expect(journalPayload(reversed, "0.10", "control").lines.slice(1)).toEqual([
      { account_id: "bank", credit_zar: "0.95" },
      { account_id: "control", credit_zar: "0.10" },
    ]);
  });
});
describe("Books periods", () => {
  const read = (query: string, today = "2026-03-12") => booksPeriod(new URLSearchParams(query), today, 3, []);
  it("compares the same elapsed days, clamping shorter months", () => {
    expect(read("").comparison).toEqual({ from: "2026-02-01", to: "2026-02-12" });
    expect(read("", "2026-03-30").comparison?.to).toBe("2026-02-28");
    expect(read("compare=year", "2024-02-29").comparison?.to).toBe("2023-02-28");
    expect(read("period=last&compare=year", "2025-03-01").comparison?.to).toBe("2024-02-29");
    expect(read("period=last&compare=none").comparison).toBeNull();
    expect(read("period=custom&from=2026-03-02&to=2026-03-04").comparison).toEqual({
      from: "2026-02-27",
      to: "2026-03-01",
    });
    expect(read("period=custom&from=2026-02-29").valid).toBe(false);
  });
  it("follows the team year and existing VAT cadence", () => {
    expect(financialYear("2024-02-02", 3)).toEqual({ from: "2023-03-01", to: "2024-02-29" });
    expect(financialYear("2024-04-02", 7)).toEqual({ from: "2023-07-01", to: "2024-06-30" });
    expect(
      vatRange("2025-01-10", [{ period_from: "2024-10-01", period_to: "2024-11-30" } as Vat201Period]),
    ).toEqual({ from: "2024-12-01", to: "2025-01-31" });
  });
  it("distinguishes partial locks from adjoining locks", () => {
    const periods = [
      { period_from: "2026-03-01", period_to: "2026-03-03", status: "locked" },
      { period_from: "2026-03-04", period_to: "2026-03-31", status: "locked" },
    ] as BooksPeriod[];
    expect(lockState(read("").range, periods)).toBe("Locked");
    expect(lockState(read("").range, periods.slice(1))).toBe("Partly locked");
    expect(lockState(read("period=last").range, periods)).toBe("Open");
  });
  it("keeps the chosen dates across screens and strips unrelated filters", () => {
    const q = new URLSearchParams("record=old&period=last&compare=year&journals.q=desk");
    expect(booksHref("/ledger?account=4010", q)).toBe("/ledger?account=4010&period=last&compare=year");
    expect(booksHref("/ledger", q, read("period=last").range)).toBe(
      "/ledger?period=custom&compare=year&from=2026-02-01&to=2026-02-28",
    );
  });
  it("forwards records, filters and every old report ID", () => {
    const q = new URLSearchParams("record=abc&journals.q=desk");
    expect(legacyBooksUrl("/journals", q)).toBe("/ledger?record=abc&journals.q=desk&view=journals");
    expect(legacyBooksUrl("/books-periods", q)).toBe("/vat201?record=abc&journals.q=desk&view=books");
    for (const tab of Object.keys(statementTabs))
      expect(
        legacyBooksUrl("/reports", new URLSearchParams("section=books&tab=" + tab + "&record=abc")),
      ).toBe("/statements?tab=" + tab + "&record=abc");
    expect(legacyBooksUrl("/reports", new URLSearchParams("section=sales"))).toBeNull();
  });
});
describe("Natural balances", () => {
  it("shows each account type positive on its normal side", () => {
    expect(naturalBalance("-250000.00", "income")).toEqual({ amount: "250000.00", side: null });
    expect(naturalBalance("-12000.00", "liability")).toEqual({ amount: "12000.00", side: null });
    expect(naturalBalance("-500", "equity")).toEqual({ amount: "500", side: null });
    expect(naturalBalance("1500.00", "asset")).toEqual({ amount: "1500.00", side: null });
    expect(naturalBalance(80, "expense")).toEqual({ amount: "80", side: null });
  });
  it("keeps a minus and names the side for a balance on the unusual side", () => {
    expect(naturalBalance("-40.00", "asset")).toEqual({ amount: "-40.00", side: "Cr" });
    expect(naturalBalance("150.00", "liability")).toEqual({ amount: "-150.00", side: "Dr" });
    expect(naturalBalance("0.00", "income")).toEqual({ amount: "0.00", side: null });
  });
});
describe("Statement figures", () => {
  it("sums in cents and reports change without dividing by zero", () => {
    expect(sum(["0.10", "0.20"])).toBe(0.3);
    expect(change("20.00", "25.00")).toEqual({ direction: "down", percent: "20.0%", diff: -5 });
    expect(change("0.01", 0).percent).toBe("—");
    expect(percent(20, 80)).toBe("25.0%");
  });
  it("does not derive margins when the server withholds cost", () => {
    expect(
      categoryMargins(
        {
          income: [],
          sales: "1",
          cost_of_sales: null,
          gross_profit: null,
          net_profit: null,
          operating_expenses: null,
        },
        [],
      ),
    ).toEqual([]);
  });
});
