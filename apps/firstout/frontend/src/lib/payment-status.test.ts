import { describe, expect, it } from "vitest";

import {
  formatInvoiceBalance,
  invoiceBalance,
  invoiceStatusTag,
  partialPaymentError,
  settlementStatusLabel,
  settlementTagType,
} from "./payment-status";

describe("settlement status", () => {
  it("labels the three payment states", () => {
    expect(settlementStatusLabel("unpaid")).toBe("Unpaid");
    expect(settlementStatusLabel("partially_paid")).toBe("Partially paid");
    expect(settlementStatusLabel("paid")).toBe("Paid");
    expect(settlementTagType("partially_paid")).toBe("blue");
    expect(settlementTagType("paid")).toBe("green");
    expect(settlementStatusLabel("unknown")).toBe("Not imported");
    expect(settlementTagType("unknown")).toBe("gray");
  });

  it("labels a fully credited invoice apart from paid and overdue", () => {
    expect(settlementStatusLabel("credited")).toBe("Credited");
    expect(settlementTagType("credited")).toBe("cyan");
    const credited = { payment_status: "credited" as const, on_account: true, is_archive: false, status: "credited" as const };
    expect(invoiceStatusTag(credited)).toEqual({ label: "Credited", type: "cyan" });
  });
});

describe("invoice balance", () => {
  it("reads a negative balance as credit owed to the customer", () => {
    expect(invoiceBalance("-115.00")).toEqual({ label: "In credit", amount: "R 115.00" });
    expect(formatInvoiceBalance("-115.00")).toBe("In credit R 115.00");
  });

  it("reads zero and positive balances as owing", () => {
    expect(invoiceBalance("0.00")).toEqual({ label: "Balance owing", amount: "R 0.00" });
    expect(invoiceBalance("-0.00")).toEqual({ label: "Balance owing", amount: "R 0.00" });
    expect(formatInvoiceBalance("1150.50")).toBe("R 1 150.50");
  });
});

describe("invoiceStatusTag", () => {
  const invoice = { payment_status: "unpaid" as const, on_account: true, is_archive: false };

  it("shows an unpaid on-account invoice as On statement until a payment", () => {
    expect(invoiceStatusTag(invoice)).toEqual({ label: "On statement", type: "purple" });
    expect(invoiceStatusTag({ ...invoice, payment_status: "partially_paid" }).label).toBe("Partially paid");
    expect(invoiceStatusTag({ ...invoice, payment_status: "paid" }).label).toBe("Paid");
  });

  it("keeps other invoices on their settlement label", () => {
    expect(invoiceStatusTag({ ...invoice, on_account: false }).label).toBe("Unpaid");
    expect(invoiceStatusTag({ ...invoice, is_archive: true }).label).toBe("Not imported");
  });

  it("shows a past-due balance as Overdue", () => {
    expect(invoiceStatusTag({ ...invoice, status: "overdue" })).toEqual({ label: "Overdue", type: "red" });
    expect(invoiceStatusTag({ ...invoice, status: "on_statement" }).label).toBe("On statement");
  });
});

describe("partialPaymentError", () => {
  const balance = "1150.00";

  it("refuses any payment once credit leaves nothing owing", () => {
    expect(partialPaymentError({ amount: "10.00", balance: "0.00", documentNumber: "INV-0001" }))
      .toBe("INV-0001 has nothing left to pay.");
    expect(partialPaymentError({ amount: "10.00", balance: "-115.00", documentNumber: "INV-0001" }))
      .toBe("INV-0001 has nothing left to pay.");
  });

  it("accepts a smaller amount and the exact balance", () => {
    const input = { balance, documentNumber: "INV-0001" };
    expect(partialPaymentError({ ...input, amount: "400.00" })).toBeNull();
    expect(partialPaymentError({ ...input, amount: "1150" })).toBeNull();
    expect(partialPaymentError({ ...input, amount: "1150.00" })).toBeNull();
    expect(partialPaymentError({ ...input, amount: "0.01" })).toBeNull();
  });

  it("rejects zero, negative, sub-cent, and overpayments in plain English", () => {
    const input = { balance, documentNumber: "INV-0004" };
    expect(partialPaymentError({ ...input, amount: "" })).toBe("Enter a payment amount.");
    expect(partialPaymentError({ ...input, amount: "0" })).toBe(
      "Payment amount must be more than zero.",
    );
    expect(partialPaymentError({ ...input, amount: "-10.00" })).toBe(
      "Payment amount must be more than zero.",
    );
    expect(partialPaymentError({ ...input, amount: "10.001" })).toBe(
      "Payment amount must be in cents.",
    );
    expect(partialPaymentError({ ...input, amount: "1150.01" })).toBe(
      "Payment is more than the R 1 150.00 still owing on INV-0004.",
    );
  });

  it("accepts comma decimals and checks cents beyond Number's exact range", () => {
    expect(partialPaymentError({
      amount: "1 150,00", balance, documentNumber: "INV-0001",
    })).toBeNull();
    expect(partialPaymentError({
      amount: "90071992547409.93", balance: "90071992547409.92", documentNumber: "INV-0001",
    })).toBe("Payment is more than the R 90 071 992 547 409.92 still owing on INV-0001.");
  });

  it("uses the bill currency when the payment is not rand", () => {
    expect(
      partialPaymentError({
        amount: "40.01",
        balance: "40.00",
        documentNumber: "BILL-0002",
        currency: "USD",
      }),
    ).toBe("Payment is more than the USD 40.00 still owing on BILL-0002.");
  });
});
