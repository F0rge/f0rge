import { describe, expect, it } from "vitest";

import { blankLine, journalDraftLinesChanged, type Line } from "./journal-lines";

const saved: Line[] = [
  { ...blankLine(0), account: "bank", debit: "R 1 200.50" },
  { ...blankLine(1), account: "income", credit: "R 1 200.50" },
];

describe("journal draft changes", () => {
  it("treats a prefilled draft and formatting on blur as pristine", () => {
    expect(journalDraftLinesChanged(saved.map((line) => ({ ...line })), saved)).toBe(false);
    expect(journalDraftLinesChanged([{ ...saved[0], debit: "1200,50" }, saved[1]], saved)).toBe(false);
  });

  it("ignores unused rows and internal row keys", () => {
    expect(journalDraftLinesChanged([blankLine(3), blankLine(4), blankLine(5)], [blankLine(0), blankLine(1)])).toBe(false);
    expect(journalDraftLinesChanged([{ ...saved[0], key: 3 }, saved[1], blankLine(4)], saved)).toBe(false);
  });

  it("protects new text and incomplete line edits", () => {
    expect(journalDraftLinesChanged([{ ...blankLine(0), debit: "1," }], [blankLine(0)])).toBe(true);
    expect(journalDraftLinesChanged([{ ...saved[0], account: "" }, saved[1]], saved)).toBe(true);
    expect(journalDraftLinesChanged([{ ...saved[0], vat: true }, saved[1]], saved)).toBe(true);
    expect(journalDraftLinesChanged([saved[0]], saved)).toBe(true);
  });
});
