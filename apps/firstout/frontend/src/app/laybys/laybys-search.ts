import { localIsoDate } from "@/lib/dates";
import type { WorkspaceFilter } from "@/lib/record-workspace-api";

export const DEFAULT_SORT = "-created_at";

/** Active: open and due from today. Overdue: open and due before today. */
export function dueFilters(overdue: boolean, today = localIsoDate()): WorkspaceFilter[] {
  return [
    { field: "status", operator: "eq", value: "open" },
    { field: "due_date", operator: overdue ? "lt" : "gte", value: today },
  ];
}
