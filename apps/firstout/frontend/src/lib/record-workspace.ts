import type {
  WorkspaceFilter,
  WorkspaceOperator,
  WorkspaceQuery,
  WorkspaceValue,
} from "./record-workspace-api";
import type { AuthUser } from "./api";
import { localIsoDate } from "./dates";

export function workspaceIdentity(user: AuthUser | null): string {
  return JSON.stringify([
    user?.team.id,
    user?.id,
    user?.role,
    [...(user?.permissions ?? [])].sort(),
  ]);
}

/**
 * The row the inline details pane shows: the one `?record=` names, else the first row.
 * A named record that is not on this page selects nothing, so the pane (and its actions)
 * never falls to another record after paging, a filter or a record leaving the list.
 */
export function workspaceActiveRecord<T>(
  items: readonly T[],
  recordId: string | null,
  getId: (item: T) => string = (item) => (item as { id: string }).id,
): T | undefined {
  return recordId ? items.find((item) => getId(item) === recordId) : items[0];
}

// Persist this reconciliation in component state when the URL key changes.
// A render-only fallback would resurrect an old draft when Back/Reset revisits it.
export function workspaceStateForKey<T extends { key: string }>(
  state: T,
  current: T,
): T {
  return state.key === current.key ? state : current;
}

export const WORKSPACE_PAGE_SIZES = [10, 25, 50, 100] as const;
export type WorkspacePageSize = (typeof WORKSPACE_PAGE_SIZES)[number];
function pageSize(value: number, fallback: WorkspacePageSize): WorkspacePageSize {
  return (WORKSPACE_PAGE_SIZES as readonly number[]).includes(value) ? (value as WorkspacePageSize) : fallback;
}
const OPERATORS: WorkspaceOperator[] = [
  "eq",
  "ne",
  "contains",
  "gt",
  "gte",
  "lt",
  "lte",
  "empty",
  "not_empty",
];
interface SearchValues {
  get: (key: string) => string | null;
}
export function isWorkspaceFilter(value: unknown): value is WorkspaceFilter {
  if (!value || typeof value !== "object") return false;
  const item = value as Record<string, unknown>;
  return (
    typeof item.field === "string" &&
    item.field.length > 0 &&
    item.field.length <= 64 &&
    OPERATORS.includes(item.operator as WorkspaceOperator) &&
    (item.value === null ||
      typeof item.value === "string" ||
      typeof item.value === "boolean" ||
      (typeof item.value === "number" && Number.isFinite(item.value)))
  );
}
/** The URL keys one workspace query owns, before its table prefix. `archived` is a legacy spelling. */
export const WORKSPACE_PARAMS = ["q", "lifecycle", "archived", "match", "filters", "sort", "direction", "size", "page"];
/** `orders` → `orders.`; the RecordWorkspace pages keep today's unprefixed keys (""). */
function keyPrefix(prefix: string): string {
  return prefix ? `${prefix}.` : "";
}
/** `defaultPageSize` applies when the URL names no (valid) page size. */
export function readWorkspaceQuery(
  values: SearchValues,
  defaultSort = "name",
  prefix = "",
  defaultPageSize: WorkspacePageSize = 25,
): WorkspaceQuery {
  const params = { get: (key: string) => values.get(keyPrefix(prefix) + key) };
  let filters: WorkspaceFilter[] = [];
  try {
    const parsed: unknown = JSON.parse(params.get("filters") || "[]");
    if (Array.isArray(parsed))
      filters = parsed.filter(isWorkspaceFilter).slice(0, 20);
  } catch {
    /* Invalid copied URLs start with no filter clauses. */
  }
  const limit = pageSize(Number(params.get("size")), defaultPageSize);
  const page = Math.max(1, Number(params.get("page")) || 1);
  const lifecycle = params.get("lifecycle");
  const sort = params.get("sort");
  return {
    q: (params.get("q") || "").slice(0, 200),
    lifecycle:
      lifecycle === "all"
        ? "all"
        : lifecycle === "archived" || params.get("archived") === "true"
          ? "archived"
          : "active",
    match: params.get("match") === "any" ? "any" : "all",
    filters,
    // A leading "-" on the default sort means newest/largest first.
    sort: sort
      ? {
          field: sort,
          direction: params.get("direction") === "desc" ? "desc" : "asc",
        }
      : {
          field: defaultSort.replace(/^-/, ""),
          direction: defaultSort.startsWith("-") ? "desc" : "asc",
        },
    limit,
    offset: (Math.min(Math.floor(page), 100000) - 1) * limit,
  };
}
export function workspaceSearch(
  query: WorkspaceQuery,
  record?: string,
): string {
  const values = new URLSearchParams();
  if (query.q) values.set("q", query.q);
  if (query.lifecycle !== "active") values.set("lifecycle", query.lifecycle);
  if (query.match !== "all") values.set("match", query.match);
  if (query.filters.length)
    values.set("filters", JSON.stringify(query.filters));
  values.set("sort", query.sort.field);
  values.set("direction", query.sort.direction);
  values.set("size", String(query.limit));
  values.set("page", String(Math.floor(query.offset / query.limit) + 1));
  if (record) values.set("record", record);
  return values.toString();
}
/**
 * `current` with one table's keys replaced by `query`; every other parameter (another table,
 * `?section=`, the SKU panel, `?new=1`) is kept. `record`: undefined keeps `?record=` as it is,
 * null removes it, a string sets it.
 */
export function mergeWorkspaceSearch(
  current: string | URLSearchParams,
  query: WorkspaceQuery,
  prefix = "",
  record?: string | null,
): string {
  const next = new URLSearchParams(current);
  for (const key of WORKSPACE_PARAMS) next.delete(keyPrefix(prefix) + key);
  for (const [key, value] of new URLSearchParams(workspaceSearch(query)))
    next.set(keyPrefix(prefix) + key, value);
  if (record === null) next.delete("record");
  else if (record !== undefined) next.set("record", record);
  return next.toString();
}
/** A column's distinct values in rows the page holds, sorted, as enum filter options. */
export function rowOptions<T>(
  rows: readonly T[] | undefined,
  read: (row: T) => string | null,
): { value: string; label: string }[] {
  return [...new Set((rows ?? []).flatMap((row) => read(row) || []))].sort().map((value) => ({ value, label: value }));
}
/**
 * A query patch that puts `filters` in place of any on the same fields, keeping the others, with
 * every condition required (`match: "all"`). For `Table.search` (createWorkspaceTable).
 */
export function replaceFilters(filters: readonly WorkspaceFilter[]) {
  return (query: WorkspaceQuery): Partial<WorkspaceQuery> => {
    const fields = new Set(filters.map((filter) => filter.field));
    return {
      match: "all",
      filters: [...query.filters.filter((filter) => !fields.has(filter.field)), ...filters],
    };
  };
}
export function selectionContext(
  query: WorkspaceQuery,
  identity: string,
  resource: string,
): string {
  return JSON.stringify([
    identity,
    resource,
    query.q,
    query.lifecycle,
    query.match,
    query.filters,
    query.sort,
  ]);
}
export function fieldOperators(
  type: string,
): { value: WorkspaceOperator; label: string }[] {
  const base: { value: WorkspaceOperator; label: string }[] = [
    { value: "eq", label: "is" },
    { value: "ne", label: "is not" },
  ];
  if (type === "text") base.push({ value: "contains", label: "contains" });
  if (type === "number" || type === "date")
    base.push(
      { value: "gt", label: "is greater than" },
      { value: "gte", label: "is at least" },
      { value: "lt", label: "is less than" },
      { value: "lte", label: "is at most" },
    );
  return [
    ...base,
    { value: "empty", label: "is empty" },
    { value: "not_empty", label: "is not empty" },
  ];
}
export function workspaceScalar(value: string, type: string): WorkspaceValue {
  if (value === "") return "";
  if (type === "boolean") return value === "true";
  if (type === "number") return Number(value);
  return value;
}
/** How a stored filter or bulk-edit value reads on screen: the option's label, never its id. */
export function filterValueLabel(
  field:
    | { type: string; options?: readonly { value: string; label: string }[] }
    | undefined,
  value: WorkspaceValue,
): string {
  const text = String(value ?? "");
  if (field?.type === "boolean" && (text === "true" || text === "false"))
    return text === "true" ? "Yes" : "No";
  if (field?.type !== "enum") return text;
  const label = field.options?.find((item) => item.value === text)?.label;
  // No option yet (list loading, failed, or record gone): keep a readable
  // value, but never print a record id.
  return label ?? (/^[0-9a-f]{8}-[0-9a-f]{4}-/i.test(text) ? "…" : text);
}
export function quickFilterValue(
  type: string,
  filter?: WorkspaceFilter,
): string {
  if (type === "number") {
    if (filter?.value !== 0) return "";
    return filter.operator === "gt"
      ? "positive"
      : filter.operator === "eq"
        ? "zero"
        : "";
  }
  return filter?.operator === "eq" ? String(filter.value) : "";
}
export interface BulkFieldChange {
  mode: "keep" | "set" | "clear";
  value: string;
}
export interface BulkFieldSchema {
  key: string;
  label: string;
  type: string;
  nullable?: boolean;
}
export function bulkPatch(
  fields: readonly BulkFieldSchema[],
  changes: Record<string, BulkFieldChange>,
): Record<string, WorkspaceValue> {
  const patch: Record<string, WorkspaceValue> = {};
  for (const field of fields) {
    const change = changes[field.key];
    if (!change || change.mode === "keep") continue;
    if (change.mode === "clear") {
      if (!field.nullable) throw new Error(`${field.label} cannot be cleared.`);
      patch[field.key] = null;
      continue;
    }
    if (!change.value.trim())
      throw new Error(`Enter a value for ${field.label.toLowerCase()}.`);
    if (field.type === "number") {
      const value = Number(change.value);
      if (!Number.isFinite(value))
        throw new Error(`${field.label} must be a number.`);
      patch[field.key] = value;
    } else if (field.type === "boolean") {
      if (change.value !== "true" && change.value !== "false")
        throw new Error(`${field.label} must be Yes or No.`);
      patch[field.key] = change.value === "true";
    } else patch[field.key] = change.value;
  }
  if (!Object.keys(patch).length)
    throw new Error("Choose at least one field to change.");
  return patch;
}

/** A sort or filter field the client engine can read: the `WorkspaceField` key and type. */
export interface WorkspaceFieldType {
  key: string;
  type: string;
}
type Scalar = string | number | boolean;
// An "enum" field is a "text" field to the API (its value is a slug or an id).
const TEXT_KINDS = ["text", "enum"];
const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/;
const ZONE_SUFFIX = /(?:z|[+-]\d{2}:?\d{2})$/i;
const DECIMAL = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i;
/** An instant: Firstout's legacy timestamps without an offset are UTC (as `shop_date`). */
function instant(text: string): Date | null {
  if (!/^\d{4}-\d{2}-\d{2}[T ]\d/.test(text)) return null;
  const date = new Date(ZONE_SUFFIX.test(text) ? text : `${text}Z`);
  return Number.isNaN(date.getTime()) ? null : date;
}
function invalid(kind: string): Error {
  return new Error(`Invalid ${kind} filter value`);
}
/** `scalar` in backend/app/services/record_workspace_filters.py. Dates compare by shop day. */
function scalar(value: unknown, kind: string): Scalar {
  if (kind === "number") {
    const text = String(value).trim();
    if (typeof value === "boolean" || !DECIMAL.test(text)) throw invalid(kind);
    return Number(text);
  }
  if (kind === "boolean") {
    if (value === true || value === "true") return true;
    if (value === false || value === "false") return false;
    throw invalid(kind);
  }
  if (kind === "date") {
    const text = String(value);
    if (DATE_ONLY.test(text)) return text;
    const at = instant(text);
    if (!at) throw invalid(kind);
    return localIsoDate(at);
  }
  // ponytail: toLowerCase, not Python's casefold; they differ only for a few letters such as ß.
  if (Array.isArray(value)) return value.map(String).join(" ").toLowerCase();
  return String(value).toLowerCase();
}
/** `_sort_scalar`: a timestamp sorts by its full UTC time, after a same-day plain date. */
function sortScalar(value: unknown, kind: string): Scalar {
  if (kind === "date") {
    const at = instant(String(value));
    if (at) return at.toISOString();
  }
  return scalar(value, kind);
}
function isEmpty(value: unknown): boolean {
  return value === null || value === undefined || value === "" || (Array.isArray(value) && !value.length);
}
function matches(value: unknown, condition: WorkspaceFilter, kind: string): boolean {
  if (condition.operator === "empty") return isEmpty(value);
  if (condition.operator === "not_empty") return !isEmpty(value);
  if (isEmpty(value)) return condition.operator === "ne";
  const left = scalar(value, kind);
  const right = scalar(condition.value, kind);
  switch (condition.operator) {
    case "eq": return left === right;
    case "ne": return left !== right;
    case "contains": return String(left).includes(String(right));
    case "gt": return left > right;
    case "gte": return left >= right;
    case "lt": return left < right;
    default: return left <= right;
  }
}
/** `validate_filters`: the same messages the API returns for a bad query. */
function validate(query: WorkspaceQuery, kinds: Map<string, string>): void {
  for (const condition of query.filters) {
    const kind = kinds.get(condition.field);
    if (!kind) throw new Error(`Unsupported filter field: ${condition.field}`);
    if (["gt", "gte", "lt", "lte"].includes(condition.operator) && kind !== "number" && kind !== "date")
      throw new Error("Ranges require a number or date field");
    if (condition.operator === "contains" && !TEXT_KINDS.includes(kind))
      throw new Error("Contains requires a text field");
    if (condition.operator !== "empty" && condition.operator !== "not_empty") {
      if (condition.value === null) throw new Error("A filter value is required");
      scalar(condition.value, kind);
    }
  }
  if (!kinds.has(query.sort.field)) throw new Error(`Unsupported sort field: ${query.sort.field}`);
}
function compare(a: Scalar, b: Scalar): number {
  return a < b ? -1 : a > b ? 1 : 0;
}
/**
 * The API's `filter_rows` for rows already in the browser, then one page of them: case-folded
 * search over text fields other than ids (`id`, `*_id`), typed ALL/ANY conditions, and a stable sort (ties by id, nulls last
 * ascending and first descending). `getValue` reads a field from a row; by default `row[field]`.
 * Throws the API's validation message for an unknown field or a bad value.
 */
export function applyWorkspaceQuery<T>(
  rows: readonly T[],
  fields: readonly WorkspaceFieldType[],
  query: WorkspaceQuery,
  getId: (row: T) => string,
  getValue: (row: T, field: string) => unknown = (row, field) => (row as Record<string, unknown>)[field],
): { items: T[]; total: number; matching: T[] } {
  const kinds = new Map(fields.map((field) => [field.key, field.type]));
  validate(query, kinds);
  const q = query.q.trim().toLowerCase();
  // Ids (`id`, `*_id`) stay filterable and sortable but never match free text, as on the API.
  const textFields = fields
    .filter((field) => TEXT_KINDS.includes(field.type) && field.key !== "id" && !field.key.endsWith("_id"))
    .map((field) => field.key);
  const matching = rows.filter((row) => {
    if (q && !textFields.some((field) => {
      const value = getValue(row, field);
      return (value ? String(value) : "").toLowerCase().includes(q);
    })) return false;
    const results = query.filters.map((condition) =>
      matches(getValue(row, condition.field), condition, kinds.get(condition.field) ?? "text"),
    );
    return !results.length || (query.match === "all" ? results.every(Boolean) : results.some(Boolean));
  });
  const kind = kinds.get(query.sort.field) ?? "text";
  const keyed = matching
    .map((row) => {
      const value = getValue(row, query.sort.field);
      const missing = value === null || value === undefined;
      return { row, id: getId(row), missing, value: missing ? "" : sortScalar(value, kind) };
    })
    .sort((a, b) => compare(a.id, b.id));
  // Python's sort(reverse=True) keeps equal keys in their id order; so does a stable sort on b, a.
  const direction = query.sort.direction === "desc" ? -1 : 1;
  keyed.sort((a, b) => direction * (Number(a.missing) - Number(b.missing) || compare(a.value, b.value)));
  const sorted = keyed.map((entry) => entry.row);
  return {
    items: sorted.slice(query.offset, query.offset + query.limit),
    total: sorted.length,
    matching: sorted,
  };
}
