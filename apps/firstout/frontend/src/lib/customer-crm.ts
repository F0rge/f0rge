import { formatZarAmount, type CustomerCrm } from "@/lib/api";

export function overdueBadgeLabel(customer: CustomerCrm): string {
  return `${customer.overdue_invoices_count} · ${formatZarAmount(customer.overdue_invoices_zar)}`;
}

export function laybyActiveBadgeLabel(customer: CustomerCrm): string {
  return `${customer.active_laybys_count} · ${formatZarAmount(customer.active_laybys_zar)}`;
}
