import { describe, expect, it } from "vitest";

import {
  exVatToIncVat,
  formatCurrencyAmount,
  formatFxGainLoss,
  formatZarAmount,
  formatZarCents,
  incVatToExVat,
  normalizeMoneyInput,
  roundHalfUp,
  roundDecimalToCents,
  vatPercentLabel,
} from "./money";

describe("currency display", () => {
  it("uses spaces and a decimal point, with the applicable currency", () => {
    expect(formatZarAmount("1234567.50")).toBe("R 1 234 567.50");
    expect(formatCurrencyAmount("-1234567.50", "USD")).toBe("USD -1 234 567.50");
    expect(formatZarAmount("0")).toBe("R 0.00");
    expect(formatZarAmount("-0.0000")).toBe("R 0.00");
    expect(formatZarAmount(null)).toBe("—");
    expect(formatZarAmount("")).toBe("—");
    expect(formatZarAmount("invalid")).toBe("—");
  });

  it("retains significant precision and rounds to cents only when requested", () => {
    expect(formatZarAmount("999999999999.9999")).toBe("R 999 999 999 999.9999");
    expect(formatZarCents("999999999999.9950")).toBe("R 1 000 000 000 000.00");
    expect(formatZarCents("999999999999.9949")).toBe("R 999 999 999 999.99");
    expect(formatFxGainLoss("-1234567.505")).toBe("Loss R 1 234 567.51");
  });
});

describe("money entry", () => {
  it("normalizes pasted or comma-decimal amounts without losing digits", () => {
    expect(normalizeMoneyInput("1 234 567,50")).toBe("1234567.50");
    expect(normalizeMoneyInput("1,234,567.50")).toBe("1234567.50");
    expect(normalizeMoneyInput("1\u00a0234.50")).toBe("1234.50");
    expect(normalizeMoneyInput("0,50")).toBe("0.50");
    expect(normalizeMoneyInput(".50")).toBe("0.50");
    expect(roundDecimalToCents("999999999999.9949")).toBe("999999999999.99");
  });

  it("rejects ambiguous comma-only amounts and malformed grouping", () => {
    expect(normalizeMoneyInput("1,234")).toBeNull();
    expect(normalizeMoneyInput("1,23,4")).toBeNull();
    expect(normalizeMoneyInput("12 34.50")).toBeNull();
    expect(normalizeMoneyInput("1.234,50")).toBeNull();
  });
});

// ADR 0003: the browser converts at the rate it is given, never a built-in 15%.
describe("VAT conversions", () => {
  it("convert at the given rate", () => {
    expect(exVatToIncVat(100, "0.1600")).toBe(116);
    expect(incVatToExVat(116, "0.1600")).toBe(100);
    expect(exVatToIncVat(100, "0.1500")).toBe(115);
    expect(incVatToExVat(100, "0.1600")).toBe(86.21);
  });

  it("round float ties up, as the server's Decimal half-up does", () => {
    expect(exVatToIncVat(1739.1, "0.1500")).toBe(1999.97);
    expect(roundHalfUp(1.005)).toBe(1.01);
    expect(roundHalfUp(-1.005)).toBe(-1.01);
    // Every cent from R0.01 to R3 000 ex VAT agrees with exact integer half-up at 15%.
    for (let cents = 1; cents <= 300_000; cents += 1) {
      const exact = Math.floor((cents * 115 + 50) / 100) / 100;
      if (exVatToIncVat(cents / 100, "0.1500") !== exact) throw new Error(`differs at ${cents}`);
    }
  });

  it("keeps VAT calculations exact near a cent at large prices", () => {
    expect(exVatToIncVat(1_000_000_008.33, "0.0006")).toBe(1_000_600_008.33);
    expect(incVatToExVat(1_000_600_008.33, "0.0006")).toBe(1_000_000_008.33);
  });

  it("label the rate as a percentage", () => {
    expect(vatPercentLabel("0.1500")).toBe("15%");
    expect(vatPercentLabel("0.1550")).toBe("15.5%");
    expect(vatPercentLabel("0.0000")).toBe("0%");
  });
});
