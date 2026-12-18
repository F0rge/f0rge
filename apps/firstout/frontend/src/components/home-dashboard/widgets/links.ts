// Where a widget's Detail sends someone, and whether they can open it.
import { isNavLinkActive, navGroupsFor, REPORT_SECTION_HREF } from "@/lib/nav";
import type { PermissionHolder } from "@/lib/permissions";
import type { WorkspaceFilter } from "@/lib/record-workspace-api";

/** The sidebar rules (lib/nav) decide: a page someone has no menu item for is not linked from Home either. */
export function canOpen(user: PermissionHolder, href: string) {
  const [path, query = ""] = href.split("?");
  const section = new URLSearchParams(query).get("section");
  return navGroupsFor(user).some((group) => group.pages.some((page) => isNavLinkActive(path, page.href, section)));
}

/** A list page with filters set. `prefix` is the table's URL prefix (orders, purchase-orders); RecordWorkspace pages have none. */
export function filtered(path: string, filters: WorkspaceFilter[], prefix = "") {
  return `${path}?${new URLSearchParams({ [prefix ? `${prefix}.filters` : "filters"]: JSON.stringify(filters) })}`;
}

export const HREF = {
  sales: REPORT_SECTION_HREF.sales,
  stock: REPORT_SECTION_HREF.stock,
  purchaseOrders: "/purchase-orders",
  // On order with suppliers: approved and not yet received.
  arriving: filtered("/purchase-orders", [
    { field: "status", operator: "ne", value: "pending_approval" },
    { field: "status", operator: "ne", value: "rejected" },
    { field: "status", operator: "ne", value: "received" },
  ], "purchase-orders"),
  reorder: "/reorder",
  // Customer orders not finished: neither invoiced nor cancelled, and past draft.
  orders: filtered("/orders", [
    { field: "status", operator: "ne", value: "draft" },
    { field: "status", operator: "ne", value: "invoiced" },
    { field: "status", operator: "ne", value: "cancelled" },
  ], "orders"),
  owed: filtered("/invoices", [{ field: "balance", operator: "gt", value: 0 }]),
  // Approved bills with something left to pay.
  bills: filtered("/bills", [
    { field: "status", operator: "ne", value: "draft" },
    { field: "status", operator: "ne", value: "awaiting_approval" },
    { field: "balance_zar", operator: "gt", value: 0 },
  ]),
  payments: "/payments",
} as const;
