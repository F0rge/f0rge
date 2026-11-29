import type { BillStatus, InvoiceListItem } from "./api";
import { formatZarAmount } from "./money";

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

function moneyToCents(value: string): number | null {
  const match = /^(-?)(\d+)(?:\.(\d{1,2}))?$/.exec(value.trim());
  if (!match) {
    return null;
  }
  const whole = Number(match[2]);
  const frac = (match[3] ?? "").padEnd(2, "0");
  const cents = whole * 100 + Number(frac);
  return match[1] ? -cents : cents;
}

/**
 * An invoice balance as staff read it. The API's balance is after payments and credit
 * notes; below zero the customer is in credit, which is not an amount owing.
 */
export function invoiceBalance(balance: string): { label: "Balance owing" | "In credit"; amount: string } {
  const value = balance.trim();
  const inCredit = value.startsWith("-") && Number(value) !== 0;
  // A zero of either sign ("-0.00") owes nothing; drop the sign so it never reads "R -0.00".
  const unsigned = value.startsWith("-") ? value.slice(1) : value;
  return {
    label: inCredit ? "In credit" : "Balance owing",
    amount: formatZarAmount(inCredit || Number(value) === 0 ? unsigned : value),
  };
}

/** One cell's text: "R 100.00" owing, or "In credit R 115.00". */
export function formatInvoiceBalance(balance: string): string {
  const { label, amount } = invoiceBalance(balance);
  return label === "In credit" ? `In credit ${amount}` : amount;
}

function formatCents(cents: number, currency: string): string {
  const negative = cents < 0;
  const abs = Math.abs(cents);
  const whole = Math.floor(abs / 100).toLocaleString("en-US");
  const frac = String(abs % 100).padStart(2, "0");
  const shown = `${negative ? "-" : ""}${whole}.${frac}`;
  if (currency.toUpperCase() === "ZAR") {
    return `R ${shown}`;
  }
  return `${currency.toUpperCase()} ${shown}`;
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
  const amount = moneyToCents(trimmed);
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
    return `Payment is more than the ${formatCents(balance, currency)} still owing on ${input.documentNumber}.`;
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
  unknown: { label: "Not imported", tag: "gray" },
};
