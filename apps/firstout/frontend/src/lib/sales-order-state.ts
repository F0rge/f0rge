import type { SalesOrder, SalesOrderLine, SalesOrderStatus } from "./api";

/** One label and tag colour per status, for the list and the order page alike. */
export const SALES_ORDER_STATUS: Record<
  SalesOrderStatus,
  { label: string; tag: "gray" | "blue" | "magenta" | "green" | "red" }
> = {
  draft: { label: "Draft", tag: "gray" },
  open: { label: "Open", tag: "blue" },
  awaiting_stock: { label: "Awaiting stock", tag: "magenta" },
  invoiced: { label: "Invoiced", tag: "green" },
  cancelled: { label: "Cancelled", tag: "red" },
};
import { can, type PermissionHolder } from "./permissions";

/**
 * "1234.5" -> 123450 cents; null for anything that is not a plain rand amount.
 * Deliberately strict: "1,500", "1 500" and "1500." are refused (with a message saying
 * so) rather than guessed, so a thousands separator can never be read as cents.
 */
export function zarToMinorUnits(value: string): number | null {
  const match = /^(0|[1-9]\d*)(?:\.(\d{1,2}))?$/.exec(value.trim());
  if (!match) return null;
  const minor = Number(match[1]) * 100 + Number((match[2] || "").padEnd(2, "0"));
  return Number.isSafeInteger(minor) ? minor : null;
}

/** Server amounts ("1150.00") to cents; they always parse. */
function minor(amount: string): number {
  return Math.round(Number(amount) * 100);
}

type OrderForActions = Pick<
  SalesOrder,
  "status" | "is_archive" | "balance" | "invoice_id" | "location_id" | "storefront_handoff_status"
> & {
  lines: Pick<SalesOrderLine, "qty" | "held_qty">[];
};

/**
 * What the server allows (backend/src/domain/sales_orders.rs) for a user with `sales.orders`.
 * Imported history is read-only. Storefront orders also refuse cancel; only the server knows.
 * The invoice issues unheld lines from the order's location, so an order with no location
 * and an unheld line cannot be invoiced (`invoiceNeedsLocation`), and nothing can set one.
 */
export function salesOrderActions(order: OrderForActions, user: PermissionHolder) {
  const allowed = can(user, "sales.orders") && !order.is_archive;
  const live = order.status === "open" || order.status === "awaiting_stock";
  // Storefront orders: the server refuses cancel (refund flow only) and invoices only an
  // imported one; the shopper paid on the storefront, so no till deposits either.
  const handoff = order.storefront_handoff_status;
  const storefront = handoff !== null;
  const invoiceable = allowed && live && order.invoice_id === null;
  const handoffBlocks = storefront && handoff !== "imported";
  const needsLocation = order.location_id === null && order.lines.some((line) => line.held_qty < line.qty);
  return {
    storefront,
    confirm: allowed && order.status === "draft",
    addDeposit: allowed && live && !storefront && minor(order.balance) > 0,
    invoice: invoiceable && !handoffBlocks && !needsLocation,
    invoiceNeedsLocation: invoiceable && !handoffBlocks && needsLocation,
    /** Why Invoice is withheld on a storefront order, for staff who could otherwise invoice. */
    invoiceBlockedByHandoff: invoiceable && handoffBlocks ? storefrontHandoffNote(handoff) : null,
    cancel: allowed && !storefront && (order.status === "draft" || live),
  };
}

function storefrontHandoffNote(status: NonNullable<SalesOrder["storefront_handoff_status"]>): string {
  if (status === "pending" || status === "processing") {
    return "The storefront handoff is still being imported; its import invoices this order.";
  }
  return `The storefront handoff needs attention (${status.replace("_", " ")}). Retry it from Storefront handoffs on the orders list; the import invoices this order.`;
}

export type LineStock =
  | { kind: "issued" | "held"; locationId: string | null }
  | { kind: "awaiting" | "not_held" | "none" };

/**
 * One line's stock as staff read it. Status comes first: invoicing marks every line held
 * (held_qty = qty) at the location it was issued from, so held means held only while the
 * order is still live.
 */
export function lineStock(
  order: Pick<SalesOrder, "status" | "awaiting_stock" | "location_id">,
  line: Pick<SalesOrderLine, "qty" | "held_qty" | "hold_location_id">,
): LineStock {
  if (order.status === "invoiced") return { kind: "issued", locationId: line.hold_location_id ?? order.location_id };
  if (order.status === "cancelled") return { kind: "none" };
  if (line.held_qty >= line.qty) return { kind: "held", locationId: line.hold_location_id };
  return { kind: order.awaiting_stock ? "awaiting" : "not_held" };
}

/** Why a deposit amount cannot be sent, or null when it can. */
export function depositProblem(amount: string, balance: string): string | null {
  const cents = zarToMinorUnits(amount);
  if (cents === null || cents <= 0) {
    return "Enter an amount in rand without spaces or commas, for example 1500 or 1500.50.";
  }
  if (cents > minor(balance)) return "That is more than the amount still owed on this order.";
  return null;
}

/**
 * What is still owed on the order itself. Once invoiced the remainder moves to the tax
 * invoice (the API's `balance` still reports it), and a cancelled order owes nothing.
 */
export function remainingOnOrder(order: Pick<SalesOrder, "status" | "balance">): string | null {
  return order.status === "invoiced" || order.status === "cancelled" ? null : order.balance;
}

/** The invoiced order's link to its tax invoice. */
export function invoiceLinkLabel(order: Pick<SalesOrder, "invoice_number">): string {
  return order.invoice_number ? `Open ${order.invoice_number}` : "Open invoice";
}
