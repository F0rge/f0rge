"use client";

import { Suspense, useEffect, useMemo, useRef, type ReactNode } from "react";
import { useAuth } from "@/lib/auth";
import {
  mergeWorkspaceSearch,
  readWorkspaceQuery,
  WORKSPACE_PAGE_SIZES,
  workspaceIdentity,
  type WorkspacePageSize,
} from "@/lib/record-workspace";
import type {
  WorkspaceQuery,
  WorkspaceResource,
  WorkspaceSelection,
} from "@/lib/record-workspace-api";
import type { WorkspaceField } from "./types";
import { useWorkspace } from "./use-workspace";
import { WorkspaceFilters } from "./workspace-filters";
import {
  WorkspaceGrid,
  WorkspaceNotices,
  type WorkspaceLifecycle,
} from "./workspace-grid";
import styles from "./record-workspace.module.css";

/** What the table knows about its rows, for column renders. */
export interface WorkspaceTableRowState {
  /**
   * The loaded rows are current: not loading, refetching or failed. Disable row actions that
   * change a record while it is false, so a click never acts on a stale row.
   */
  current: boolean;
}
export interface WorkspaceTableColumn<T, C> {
  /** Also the sort field when `sortable`; a sortable key must be one of the `fields`. */
  key: string;
  label: string;
  render: (row: T, context: C, state: WorkspaceTableRowState) => ReactNode;
  numeric?: boolean;
  sortable?: boolean;
}
export type WorkspaceTableSource =
  /** POST /record-workspaces/{resource}/query: filters, sort and paging on the server. */
  | { kind: "server"; resource: WorkspaceResource }
  /** The page passes `rows`; the same query runs in the browser (applyWorkspaceQuery). */
  | { kind: "rows" };
/** A table, declared once at module level. */
export interface WorkspaceTableDefinition<T, C> {
  /** Stable: DOM ids and the default URL prefix (`orders` → `?orders.q=`). */
  id: string;
  /** The list heading. */
  title: string;
  plural: string;
  singular: string;
  source: WorkspaceTableSource;
  columns: readonly WorkspaceTableColumn<T, C>[];
  /** Search, quick and advanced filter fields; a function for options only known at runtime. */
  fields: readonly WorkspaceField[] | ((context: C) => readonly WorkspaceField[]);
  /**
   * A field key; a leading "-" sorts descending. Ties keep id order: the API's `filter_rows`
   * sorts by one field, so a second sort key means a sortable composite field instead.
   */
  defaultSort: string;
  /** The page size when the URL names none: one of WORKSPACE_PAGE_SIZES, 25 by default. */
  defaultPageSize?: WorkspacePageSize;
  getRowId: (row: T) => string;
  /** Names a row for its checkbox ("Select …"). */
  getRowLabel: (row: T) => string;
  /** Server source: the Active / Archived (/ All) switch with counts. */
  lifecycle?: WorkspaceLifecycle;
  searchPlaceholder?: string;
  /** Wording for an empty list before any search or filter; otherwise "No {plural} found". */
  empty?: { title: string; description: string };
  /** Defaults to `id`. null keeps the query in component state instead of the URL. */
  urlPrefix?: string | null;
  /** Rows source: read a field from a row; `row[field]` by default. */
  getValue?: (row: T, field: string) => unknown;
}
export interface WorkspaceTableSelection<T> {
  ids: string[];
  /** Selected rows the page holds: all of them for a rows source, this page's for a server one. */
  rows: T[];
  count: number;
  /** For WorkspaceBulkDialog: ids and revisions, or a frozen "all matching" snapshot. */
  selection: WorkspaceSelection;
  query: WorkspaceQuery;
  /** The server can run bulk actions (it has a signing key). Always false for a rows source. */
  bulkAvailable: boolean;
  clear: () => void;
}
export type WorkspaceTableProps<T, C> = (undefined extends C
  ? { context?: C }
  : { context: C }) & {
  /** A change reloads a server table in place and clears the selection. */
  refreshKey?: number;
  /** Rendered in the list heading row. */
  headerActions?: ReactNode;
  /** Rendered above the filters, e.g. KPI tiles. */
  summary?: ReactNode;
  /** Checkboxes, "select all matching" and the batch bar. */
  selection?: {
    /** Whether the checkbox column shows at all for this query; always by default. */
    enabled?: (state: { query: WorkspaceQuery; bulkAvailable: boolean }) => boolean;
    isSelectable?: (row: T) => boolean;
    renderActions: (selection: WorkspaceTableSelection<T>) => ReactNode;
  };
  /** The row shown with the active style, e.g. the record open in a side pane. */
  activeId?: string | null;
  /**
   * Rows open: a click anywhere on a row (outside its own links, buttons and inputs), and for
   * keyboard users the first cell, which becomes a button. Keep the first column's render to
   * plain content (no links or buttons). `pageRows` is the current page, in order.
   */
  onRowOpen?: (row: T, pageRows: readonly T[]) => void;
  /** Rows that open with `onRowOpen`; every row by default. Others get no button or row click. */
  canOpenRow?: (row: T) => boolean;
  /** Opening a row shows a dialog (the first-cell button says so). */
  rowOpensDialog?: boolean;
  /**
   * The current page of rows changed: first load, paging, sorting, filters or a reload. Once the
   * list settles with nothing to show, empty or failed to load, it receives `[]`; it is not
   * called while the first page is still loading.
   */
  onPageItems?: (rows: readonly T[]) => void;
  /** Rows source only. */
  rows?: readonly T[];
  loading?: boolean;
  error?: Error | null;
  onRetry?: () => void;
  empty?: WorkspaceTableDefinition<T, C>["empty"];
};

const NO_ROWS: readonly never[] = [];
const noop = () => {};
type QueryPatch = Partial<WorkspaceQuery> | ((query: WorkspaceQuery) => Partial<WorkspaceQuery>);

/**
 * The one way to build a Firstout data table: search, quick and advanced filters, sortable
 * headers, count, skeleton, empty and error states, selection and pagination, with the query
 * in the URL under the table's own prefix.
 */
export function createWorkspaceTable<T, C = undefined>(
  definition: WorkspaceTableDefinition<T, C>,
) {
  const resource =
    definition.source.kind === "server" ? definition.source.resource : undefined;
  const urlPrefix =
    definition.urlPrefix === undefined ? definition.id : definition.urlPrefix;
  const { defaultPageSize } = definition;
  // The type allows only these; a cast or plain JS could still pass another number.
  if (defaultPageSize !== undefined && !WORKSPACE_PAGE_SIZES.includes(defaultPageSize))
    throw new Error(`${definition.id}: defaultPageSize must be one of ${WORKSPACE_PAGE_SIZES.join(", ")}`);
  // Sortable columns plus the default sort, which need not be a column.
  const sortFields = [
    ...definition.columns.filter((column) => column.sortable).map((column) => column.key),
    ...(definition.defaultSort ? [definition.defaultSort.replace(/^-/, "")] : []),
  ];

  function Content(props: WorkspaceTableProps<T, C>) {
    const context = props.context as C;
    const built =
      typeof definition.fields === "function"
        ? definition.fields(context)
        : definition.fields;
    // Pages pass a new context each render; keep the fields' identity while their content is the
    // same, so a rows table does not re-run its query on every keystroke.
    const fieldsKey = JSON.stringify(built);
    // eslint-disable-next-line react-hooks/exhaustive-deps
    const fields = useMemo(() => built, [fieldsKey]);
    const workspace = useWorkspace<T>({
      key: resource ?? definition.id,
      resource,
      defaultSort: definition.defaultSort,
      defaultPageSize,
      urlPrefix,
      getRowId: definition.getRowId,
      isSelectable: props.selection?.isSelectable,
      sortFields,
      rows: resource
        ? undefined
        : {
            rows: props.rows ?? (props.loading || props.error ? undefined : NO_ROWS),
            loading: props.loading ?? false,
            error: props.error,
            onRetry: props.onRetry ?? noop,
            fields,
            getValue: definition.getValue,
          },
    });
    // refreshKey refetches in place rather than keying the query (which would flash skeletons).
    const reload = useRef(workspace.reload);
    useEffect(() => {
      reload.current = workspace.reload;
    });
    const refreshKey = props.refreshKey ?? 0;
    const seenRefreshKey = useRef(refreshKey);
    useEffect(() => {
      if (seenRefreshKey.current === refreshKey) return;
      seenRefreshKey.current = refreshKey;
      reload.current();
    }, [refreshKey]);
    const onPageItems = useRef(props.onPageItems);
    useEffect(() => {
      onPageItems.current = props.onPageItems;
    });
    // Rows tables rebuild the page on every render; tell the page only when its rows change.
    const pageItems = useRef<readonly T[] | null>(null);
    // A failed load settles on no rows, so the page never waits on rows that will not come.
    const items = workspace.result.data?.items ?? (workspace.result.error ? NO_ROWS : undefined);
    useEffect(() => {
      if (!items) return;
      const seen = pageItems.current;
      if (seen && seen.length === items.length && seen.every((row, index) => row === items[index])) return;
      pageItems.current = items;
      onPageItems.current?.(items);
    }, [items]);
    const { selection, onRowOpen, canOpenRow, activeId } = props;
    const state: WorkspaceTableRowState = { current: workspace.current };
    const open = onRowOpen && ((row: T) => onRowOpen(row, workspace.items));
    const bulkAvailable = workspace.result.data?.bulk_available === true;
    const selecting = selection?.enabled?.({ query: workspace.query, bulkAvailable }) ?? true;
    return (
      <div className={styles.page}>
        {props.summary}
        <WorkspaceFilters
          resource={definition.id}
          fields={fields}
          query={workspace.query}
          search={workspace.search}
          onSearch={workspace.setSearch}
          update={workspace.update}
          searchLabel={`Search ${definition.plural}`}
          searchPlaceholder={definition.searchPlaceholder}
        />
        <WorkspaceNotices
          error={workspace.result.error}
          selectionNotice={workspace.selectionNotice}
        />
        <WorkspaceGrid
          id={definition.id}
          label={`${definition.title} list`}
          title={definition.title}
          plural={definition.plural}
          singular={definition.singular}
          headerActions={props.headerActions}
          lifecycle={resource ? definition.lifecycle : undefined}
          columns={definition.columns.map((column, index) => ({
            ...column,
            render: (row: T) => {
              const content = column.render(row, context, state);
              if (index || !open || (canOpenRow && !canOpenRow(row))) return content;
              return (
                <button
                  type="button"
                  className={styles.rowOpen}
                  aria-current={activeId === definition.getRowId(row) ? "true" : undefined}
                  aria-haspopup={props.rowOpensDialog ? "dialog" : undefined}
                  onClick={() => open(row)}
                >
                  {content}
                </button>
              );
            },
          }))}
          activeId={activeId ?? undefined}
          onRowClick={open}
          canOpenRow={canOpenRow}
          workspace={workspace}
          getRowLabel={definition.getRowLabel}
          empty={props.empty ?? definition.empty}
          selection={
            selection && selecting ? {
              enabled: true,
              isSelectable: selection.isSelectable,
              actions: selection.renderActions({
                ids: workspace.selectedIds,
                rows: workspace.selectedRows,
                count: workspace.selectedCount,
                selection: workspace.selected,
                query: workspace.query,
                bulkAvailable,
                clear: workspace.clearSelection,
              }),
            } : undefined
          }
        />
      </div>
    );
  }

  function WorkspaceTable(props: WorkspaceTableProps<T, C>) {
    const { user } = useAuth();
    // A new actor, organisation or grant starts from a fresh query, search and selection.
    return (
      <Suspense fallback={null}>
        <Content key={workspaceIdentity(user)} {...props} />
      </Suspense>
    );
  }
  WorkspaceTable.displayName = `WorkspaceTable(${definition.id})`;
  /**
   * The URL search string (no "?") that sets this table's query from outside it, e.g. a KPI
   * tile or a deep link: `current` with the patch applied, back on page one unless the patch
   * names an offset. Other tables' keys and page parameters stay. `record`: undefined keeps
   * `?record=`, null drops it, a string sets it. Not for `urlPrefix: null` tables.
   */
  WorkspaceTable.search = (
    current: URLSearchParams | string,
    patch: QueryPatch,
    record?: string | null,
  ): string => {
    if (urlPrefix === null) throw new Error(`${definition.id} keeps its query off the URL`);
    const params = new URLSearchParams(current);
    const query = readWorkspaceQuery(params, definition.defaultSort, urlPrefix, defaultPageSize);
    const changes = typeof patch === "function" ? patch(query) : patch;
    return mergeWorkspaceSearch(params, { ...query, offset: 0, ...changes }, urlPrefix, record);
  };
  return WorkspaceTable;
}
