import { formatZarAmount, type CustomerCrm } from "@/lib/api";

export function overdueBadgeLabel(customer: CustomerCrm): string {
  return `${customer.overdue_invoices_count} · ${formatZarAmount(customer.overdue_invoices_zar)}`;
}

export function laybyActiveBadgeLabel(customer: CustomerCrm): string {
  return `${customer.active_laybys_count} · ${formatZarAmount(customer.active_laybys_zar)}`;
}

export function matchesCustomerQuery(
  customerId: string,
  customerName: string,
  query: string,
): boolean {
  const trimmed = query.trim();
  if (!trimmed) {
    return true;
  }
  return customerId === trimmed || customerName.toLowerCase() === trimmed.toLowerCase();
}
