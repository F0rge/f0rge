import type { BillStatus, InvoiceListItem } from "./api";
import { formatCurrencyAmount, formatZarAmount, normalizeMoneyInput } from "./money";

export type SettlementStatus = InvoiceListItem["payment_status"];

export function settlementStatusLabel(status: SettlementStatus): string {
  switch (status) {
    case "unpaid":
      return "Unpaid";
    case "partially_paid":
      return "Partially paid";
    case "paid":
      return "Paid";
    case "credited":
      return "Credited";
    case "unknown":
      return "Not imported";
  }
}

export function settlementTagType(status: SettlementStatus): "gray" | "blue" | "green" | "cyan" {
  switch (status) {
    case "unpaid":
      return "gray";
    case "partially_paid":
      return "blue";
    case "paid":
      return "green";
    case "credited":
      return "cyan";
    case "unknown":
      return "gray";
  }
}

/** Invoice status tag: an unpaid invoice issued on account reads "On statement"; past due, "Overdue". */
export function invoiceStatusTag(invoice: {
  payment_status: SettlementStatus;
  on_account: boolean;
  is_archive: boolean;
  status?: InvoiceListItem["status"];
}): { label: string; type: "gray" | "blue" | "green" | "cyan" | "purple" | "red" } {
  if (invoice.status === "overdue") {
    return { label: "Overdue", type: "red" };
  }
  const status = invoice.is_archive ? "unknown" : invoice.payment_status;
  if (status === "unpaid" && invoice.on_account) {
    return { label: "On statement", type: "purple" };
  }
  return { label: settlementStatusLabel(status), type: settlementTagType(status) };
}

function moneyToCents(value: string): bigint | null {
  const match = /^([+-]?)(\d+)(?:\.(\d{1,2}))?$/.exec(value.trim());
  if (!match) {
    return null;
  }
  return BigInt(match[1] + match[2] + (match[3] ?? "").padEnd(2, "0"));
}

/**
 * An invoice balance as staff read it. The API's balance is after payments and credit
 * notes; below zero the customer is in credit, which is not an amount owing.
 */
export function invoiceBalance(balance: string): { label: "Balance owing" | "In credit"; amount: string } {
  const value = balance.trim();
  const inCredit = /^-\d+(?:\.\d+)?$/.test(value) && /[1-9]/.test(value);
  return {
    label: inCredit ? "In credit" : "Balance owing",
    amount: formatZarAmount(inCredit ? value.slice(1) : value),
  };
}

/** One cell's text: "R 100.00" owing, or "In credit R 115.00". */
export function formatInvoiceBalance(balance: string): string {
  const { label, amount } = invoiceBalance(balance);
  return label === "In credit" ? `In credit ${amount}` : amount;
}

export function partialPaymentError(input: {
  amount: string;
  balance: string;
  documentNumber: string;
  currency?: string;
}): string | null {
  const currency = input.currency ?? "ZAR";
  const trimmed = input.amount.trim();
  if (!trimmed) {
    return "Enter a payment amount.";
  }
  if (trimmed.startsWith("-")) {
    return "Payment amount must be more than zero.";
  }
  const normalized = normalizeMoneyInput(trimmed);
  const amount = normalized === null ? null : moneyToCents(normalized);
  if (amount === null) {
    return "Payment amount must be in cents.";
  }
  if (amount <= 0) {
    return "Payment amount must be more than zero.";
  }
  const balance = moneyToCents(input.balance);
  if (balance === null) {
    return "Payment amount must be in cents.";
  }
  if (balance <= 0) {
    return `${input.documentNumber} has nothing left to pay.`;
  }
  if (amount > balance) {
    return `Payment is more than the ${formatCurrencyAmount(input.balance, currency)} still owing on ${input.documentNumber}.`;
  }
  return null;
}

export const BILL_STATUS: Record<
  BillStatus,
  { label: string; tag: "gray" | "purple" | "blue" | "teal" | "red" | "green" }
> = {
  draft: { label: "Draft", tag: "gray" },
  awaiting_approval: { label: "Awaiting approval", tag: "purple" },
  unpaid: { label: "Unpaid", tag: "blue" },
  partially_paid: { label: "Partially paid", tag: "teal" },
  overdue: { label: "Overdue", tag: "red" },
  paid: { label: "Paid", tag: "green" },
  void: { label: "Void", tag: "gray" },
  unknown: { label: "Not imported", tag: "gray" },
};
