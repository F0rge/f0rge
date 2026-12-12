import { describe, expect, it } from "vitest";
import { csvText, safeCell } from "./csv";

describe("CSV cells", () => {
  it("neutralises typed text a spreadsheet would run as a formula", () => {
    expect(safeCell('=HYPERLINK("http://x","y")')).toBe('\'=HYPERLINK("http://x","y")');
    expect(safeCell("+Till float")).toBe("'+Till float");
    expect(safeCell("@Rent")).toBe("'@Rent");
    expect(safeCell("\tX")).toBe("'\tX");
    expect(safeCell("\rX")).toBe("'\rX");
    expect(safeCell("-cmd")).toBe("'-cmd");
  });
  it("keeps amounts, negative ones included, as numbers", () => {
    expect(safeCell("-125.50")).toBe("-125.50");
    expect(safeCell("12")).toBe("12");
    expect(csvText(["Memo", "Amount"], [["=1+1", "-5.00"]])).toBe('"Memo","Amount"\n"\'=1+1","-5.00"');
  });
});
