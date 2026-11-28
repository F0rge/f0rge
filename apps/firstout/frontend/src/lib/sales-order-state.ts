import type { SalesOrder } from "./api";
import { can, type PermissionHolder } from "./permissions";

/** "1234.5" -> 123450 cents; null for anything that is not a plain rand amount. */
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

type OrderForActions = Pick<SalesOrder, "status" | "is_archive" | "balance" | "invoice_id">;

/**
 * What the server allows (services/sales_orders.py) for a user with `sales.orders`.
 * Imported history is read-only. Storefront orders also refuse cancel; only the server knows.
 */
export function salesOrderActions(order: OrderForActions, user: PermissionHolder) {
  const allowed = can(user, "sales.orders") && !order.is_archive;
  const live = order.status === "open" || order.status === "awaiting_stock";
  return {
    confirm: allowed && order.status === "draft",
    addDeposit: allowed && live && minor(order.balance) > 0,
    invoice: allowed && live && order.invoice_id === null,
    cancel: allowed && (order.status === "draft" || live),
  };
}

/** Why a deposit amount cannot be sent, or null when it can. */
export function depositProblem(amount: string, balance: string): string | null {
  const cents = zarToMinorUnits(amount);
  if (cents === null || cents <= 0) return "Enter an amount in rand, for example 1500 or 1500.50.";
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

/**
 * PENDING API FIELD `invoice_number` on SalesOrderResponse. When the generated types have it:
 *   return order.invoice_number ? `Open ${order.invoice_number}` : "Open invoice";
 */
export function invoiceLinkLabel(order: Pick<SalesOrder, "invoice_id">): string {
  void order;
  return "Open invoice";
}
