import type { Quote, QuoteState } from "./api";
import { localIsoDate } from "./dates";
import { can, type PermissionHolder } from "./permissions";
import { statementDueDate } from "./till-statement";

export const QUOTE_VALID_DAYS = 14;

export const QUOTE_STATES: readonly {
  value: QuoteState;
  label: string;
  tag: "blue" | "gray" | "green" | "purple" | "red";
}[] = [
  { value: "open", label: "Open", tag: "blue" },
  { value: "expired", label: "Expired", tag: "gray" },
  { value: "converted", label: "Converted", tag: "green" },
  { value: "accepted", label: "Accepted", tag: "purple" },
  { value: "cancelled", label: "Cancelled", tag: "red" },
];

export function quoteStateInfo(state: QuoteState) {
  return QUOTE_STATES.find((item) => item.value === state) ?? QUOTE_STATES[0];
}

/** The list's state for one quote: open quotes past their date read as expired. */
export function quoteState(
  quote: Pick<Quote, "status" | "valid_until">,
  today: string = localIsoDate(),
): QuoteState {
  if (quote.status === "draft" || quote.status === "sent" || quote.status === "expired") {
    return quote.status === "expired" || (quote.valid_until !== null && quote.valid_until < today)
      ? "expired"
      : "open";
  }
  return quote.status;
}

/** Editing, deleting and "Open in till" are for open (and expired) quotes only. */
export function isQuoteOpen(quote: Pick<Quote, "status">): boolean {
  return quote.status === "draft" || quote.status === "sent" || quote.status === "expired";
}

export function defaultValidUntil(today: string = localIsoDate()): string {
  return statementDueDate(today, QUOTE_VALID_DAYS, undefined);
}

/**
 * What the server allows on a saved quote (services/quotes.py), for a user with
 * `sales.quotes`. Accept and cancel take draft or sent; an expired status takes neither.
 */
export function quoteActions(quote: Pick<Quote, "status">, user: PermissionHolder) {
  const allowed = can(user, "sales.quotes");
  const live = quote.status === "draft" || quote.status === "sent";
  return {
    markSent: allowed && quote.status === "draft",
    accept: allowed && live,
    cancel: allowed && live,
  };
}

/** Where an accepted quote points: its sales order, else the orders list. */
export function acceptedQuoteOrderLink(
  quote: Pick<Quote, "sales_order_id" | "so_number">,
): { href: string; label: string } {
  if (!quote.sales_order_id) return { href: "/orders", label: "Find it in Orders" };
  return { href: `/orders/${quote.sales_order_id}`, label: `Open ${quote.so_number ?? "sales order"}` };
}
