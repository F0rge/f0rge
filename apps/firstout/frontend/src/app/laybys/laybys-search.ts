import { localIsoDate } from "@/lib/dates";
import { mergeWorkspaceSearch, readWorkspaceQuery } from "@/lib/record-workspace";
import type { WorkspaceFilter } from "@/lib/record-workspace-api";

export const DEFAULT_SORT = "-created_at";

/**
 * The laybys table's URL (`laybys.` keys) with `filters` replacing any on the same fields:
 * `?customer=` from a customer page, and the old Active and Overdue views.
 */
export function laybysSearch(params: URLSearchParams, filters: WorkspaceFilter[]): string {
  const next = new URLSearchParams(params);
  next.delete("customer");
  const query = readWorkspaceQuery(next, DEFAULT_SORT, "laybys");
  const fields = new Set(filters.map((filter) => filter.field));
  return mergeWorkspaceSearch(next, {
    ...query,
    match: "all",
    offset: 0,
    filters: [...query.filters.filter((filter) => !fields.has(filter.field)), ...filters],
  }, "laybys");
}

/** Active: open and due from today. Overdue: open and due before today. */
export function dueFilters(overdue: boolean, today = localIsoDate()): WorkspaceFilter[] {
  return [
    { field: "status", operator: "eq", value: "open" },
    { field: "due_date", operator: overdue ? "lt" : "gte", value: today },
  ];
}
