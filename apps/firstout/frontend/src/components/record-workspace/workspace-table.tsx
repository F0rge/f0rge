"use client";

import { Suspense, useEffect, useRef, type ReactNode } from "react";
import { useAuth } from "@/lib/auth";
import { workspaceIdentity } from "@/lib/record-workspace";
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

export interface WorkspaceTableColumn<T, C> {
  /** Also the sort field when `sortable`; a sortable key must be one of the `fields`. */
  key: string;
  label: string;
  render: (row: T, context: C) => ReactNode;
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
  /** A field key; a leading "-" sorts descending. */
  defaultSort: string;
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
    isSelectable?: (row: T) => boolean;
    renderActions: (selection: WorkspaceTableSelection<T>) => ReactNode;
  };
  /** Rows source only. */
  rows?: readonly T[];
  loading?: boolean;
  error?: Error | null;
  onRetry?: () => void;
};

const NO_ROWS: readonly never[] = [];
const noop = () => {};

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

  function Content(props: WorkspaceTableProps<T, C>) {
    const context = props.context as C;
    const fields =
      typeof definition.fields === "function"
        ? definition.fields(context)
        : definition.fields;
    const workspace = useWorkspace<T>({
      key: resource ?? definition.id,
      resource,
      defaultSort: definition.defaultSort,
      urlPrefix,
      getRowId: definition.getRowId,
      isSelectable: props.selection?.isSelectable,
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
    const { selection } = props;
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
          columns={definition.columns.map((column) => ({
            ...column,
            render: (row: T) => column.render(row, context),
          }))}
          workspace={workspace}
          getRowLabel={definition.getRowLabel}
          empty={definition.empty}
          selection={
            selection && {
              enabled: true,
              isSelectable: selection.isSelectable,
              actions: selection.renderActions({
                ids: workspace.selectedIds,
                rows: workspace.selectedRows,
                count: workspace.selectedCount,
                selection: workspace.selected,
                query: workspace.query,
                bulkAvailable: workspace.result.data?.bulk_available === true,
                clear: workspace.clearSelection,
              }),
            }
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
  return WorkspaceTable;
}
