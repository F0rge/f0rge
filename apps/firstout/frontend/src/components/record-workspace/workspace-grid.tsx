"use client";

import { ArrowDown, ArrowUp, Catalog, Close } from "@carbon/icons-react";
import {
  Button,
  Checkbox,
  InlineNotification,
  Pagination,
  SkeletonPlaceholder,
  SkeletonText,
} from "@carbon/react";
import { useState, type ReactNode, type Ref } from "react";
import { ApiError } from "@/lib/api";
import { WORKSPACE_PAGE_SIZES } from "@/lib/record-workspace";
import type { WorkspaceQuery } from "@/lib/record-workspace-api";
import type { Workspace } from "./use-workspace";
import styles from "./record-workspace.module.css";

export interface WorkspaceGridColumn<T> {
  key: string;
  label: string;
  render: (row: T) => ReactNode;
  numeric?: boolean;
  /** Sorts by the column key. */
  sortable?: boolean;
  /** Loading placeholder; a text line by default. */
  skeleton?: ReactNode;
}
export interface WorkspaceLifecycle {
  activeLabel: string;
  archivedLabel: string;
  /** Adds a third "all" view (active and archived together). */
  allLabel?: string;
}
export interface WorkspaceGridProps<T> {
  /** DOM id prefix. */
  id: string;
  /** The list section's accessible name, e.g. "Customers list". */
  label: string;
  title: ReactNode;
  plural: string;
  singular?: string;
  headerActions?: ReactNode;
  lifecycle?: WorkspaceLifecycle;
  columns: readonly WorkspaceGridColumn<T>[];
  workspace: Workspace<T>;
  getRowLabel: (row: T) => string;
  /** Checkboxes and the batch bar. Rows can be checked when `enabled` and the list is current. */
  selection?: {
    enabled: boolean;
    isSelectable?: (row: T) => boolean;
    actions?: ReactNode;
  };
  activeId?: string;
  /**
   * A click anywhere on a row opens it; clicks on the row's own links, buttons and inputs do
   * not. Mouse only: the caller also gives keyboard users a button in the row.
   */
  onRowClick?: (row: T) => void;
  /** Rows `onRowClick` applies to; every row by default. */
  canOpenRow?: (row: T) => boolean;
  /** Shown when nothing matches before any search or filter (e.g. "Nothing to reorder"). */
  empty?: { title: string; description: string };
  scrollRef?: Ref<HTMLDivElement>;
}
const LIFECYCLES = ["active", "archived", "all"] as const;
// A row click inside one of these belongs to the control, not to the row.
const INTERACTIVE = "a, button, input, select, textarea, label";

/** Load errors and the selection limit, shown above the list. */
export function WorkspaceNotices({ error, selectionNotice }: {
  error: Error | null;
  selectionNotice: string | null;
}) {
  return (
    <>
      {error && (
        <InlineNotification
          kind="error"
          title={
            error instanceof ApiError && error.status === 403
              ? "Access denied"
              : "Could not load records"
          }
          subtitle={error.message}
          hideCloseButton
          lowContrast
        />
      )}
      {selectionNotice && (
        <InlineNotification
          kind="info"
          title="Selection limit"
          subtitle={selectionNotice}
          hideCloseButton
          lowContrast
        />
      )}
    </>
  );
}

/**
 * The standard list: heading with count, lifecycle switch, batch bar, sortable table with
 * skeleton rows, empty and error states, and pagination. RecordWorkspace and
 * createWorkspaceTable both render their rows through it.
 */
export function WorkspaceGrid<T>({
  id,
  label,
  title,
  plural,
  singular,
  headerActions,
  lifecycle,
  columns,
  workspace,
  getRowLabel,
  selection,
  activeId,
  onRowClick,
  canOpenRow,
  empty,
  scrollRef,
}: WorkspaceGridProps<T>) {
  const { query, result, items, current, getRowId } = workspace;
  const [previousTotal, setPreviousTotal] = useState<number | null>(null);
  const currentTotal = result.data?.total;
  if (currentTotal !== undefined && currentTotal !== previousTotal) {
    setPreviousTotal(currentTotal);
  }
  const error = result.error;
  // A definition's own wording for a list that is empty before any search or filter.
  const unfilteredEmpty = empty && !query.q && !query.filters.length ? empty : null;
  const selectable = selection
    ? items.filter((item) => selection.isSelectable?.(item) ?? true)
    : [];
  const allPageChecked =
    selectable.length > 0 &&
    selectable.every((item) => workspace.isChecked(getRowId(item)));
  const somePageChecked = selectable.some((item) =>
    workspace.isChecked(getRowId(item)),
  );
  const checkDisabled = !selection?.enabled || !current;
  const sortBy = (field: string): WorkspaceQuery["sort"] => ({
    field,
    direction:
      query.sort.field === field && query.sort.direction === "asc"
        ? "desc"
        : "asc",
  });
  return (
    <section
      className={`${styles.list}${result.isPending ? " firstout-loading-motion" : ""}`}
      aria-label={label}
      aria-busy={result.isFetching}
    >
      {result.isPending && (
        <span className="firstout-sr-only" role="status">Loading {plural}…</span>
      )}
      <div className={styles.listHeading}>
        <div>
          <h2>{title}</h2>
          {result.isPending ? (
            <SkeletonText width="6rem" aria-hidden="true" />
          ) : (
            <p role="status" aria-live="polite">
              {!result.data
                ? "Records unavailable"
                : `${result.data.total} ${result.data.total === 1 && singular ? singular : plural}${query.q || query.filters.length ? " match your filters" : ""}`}
            </p>
          )}
        </div>
        {headerActions && <div className={styles.actions}>{headerActions}</div>}
      </div>
      {lifecycle && (
        <div className={styles.lifecycle} role="group" aria-label="Record status">
          {LIFECYCLES.filter((value) => value !== "all" || lifecycle.allLabel).map((value) => (
            <button
              key={value}
              aria-pressed={query.lifecycle === value}
              onClick={() => workspace.update({ lifecycle: value })}
            >
              {value === "active"
                ? lifecycle.activeLabel
                : value === "archived"
                  ? lifecycle.archivedLabel
                  : lifecycle.allLabel}
              {result.isPending ? (
                <SkeletonPlaceholder aria-hidden="true" style={{ width: "1.5rem", height: "1.375rem" }} />
              ) : (
                <span>
                  {value === "all"
                    ? (result.data?.counts.active ?? 0) + (result.data?.counts.archived ?? 0)
                    : (result.data?.counts[value] ?? 0)}
                </span>
              )}
            </button>
          ))}
        </div>
      )}
      {selection?.enabled && workspace.selectedCount > 0 && (
        <>
          <div className={styles.batch} role="region" aria-label="Bulk actions">
            <strong>{workspace.selectedCount} selected</strong>
            {selection.actions}
            <Button
              kind="ghost"
              size="sm"
              hasIconOnly
              renderIcon={Close}
              iconDescription="Clear selection"
              onClick={workspace.clearSelection}
            />
          </div>
          <div className={styles.selectionScope}>
            <span>
              {workspace.selected.selection_token
                ? "Selection frozen across matching records; newer records are excluded"
                : "Selected records across pages"}
            </span>
            {!workspace.selected.selection_token &&
              workspace.selectedCount <
                ((workspace.canSelectAll ? result.data?.selection_count : result.data?.total) ?? 0) &&
              (workspace.canSelectAll ? (
                <button onClick={workspace.selectAll}>
                  Select all {result.data?.selection_count} matching
                </button>
              ) : (
                <span>Refine your filters to select all; maximum 500 records.</span>
              ))}
          </div>
        </>
      )}
      <div
        className={styles.tableScroll}
        ref={scrollRef}
        role="region"
        aria-label={`${label} table`}
        tabIndex={0}
      >
        {result.isPending || items.length ? (
          <table className={styles.table}>
            <thead>
              <tr>
                {selection && (
                  <th className={styles.check}>
                    <Checkbox
                      id={`${id}-select-page`}
                      labelText="Select records on this page"
                      hideLabel
                      disabled={checkDisabled || !selectable.length}
                      checked={allPageChecked}
                      indeterminate={somePageChecked && !allPageChecked}
                      onChange={(_, { checked }) =>
                        workspace.togglePage(checked, selectable.map(getRowId))
                      }
                    />
                  </th>
                )}
                {columns.map((column) => (
                  <th
                    key={column.key}
                    aria-sort={column.sortable
                      ? query.sort.field === column.key
                        ? query.sort.direction === "asc" ? "ascending" : "descending"
                        : "none"
                      : undefined}
                    className={column.numeric ? styles.numeric : undefined}
                  >
                    {column.sortable ? (
                      <button
                        className={styles.sort}
                        onClick={() => workspace.update({ sort: sortBy(column.key) })}
                      >
                        {column.label}
                        {query.sort.field === column.key ? (
                          query.sort.direction === "asc" ? (
                            <ArrowUp size={12} />
                          ) : (
                            <ArrowDown size={12} />
                          )
                        ) : null}
                      </button>
                    ) : (
                      column.label
                    )}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {result.isPending ? Array.from({ length: 3 }, (_, index) => (
                <tr aria-hidden="true" key={index}>
                  {selection && (
                    <td className={styles.check}>
                      <SkeletonPlaceholder style={{ width: "1rem", height: "1rem" }} />
                    </td>
                  )}
                  {columns.map((column) => (
                    <td key={column.key} className={column.numeric ? styles.numeric : undefined}>
                      {column.skeleton ?? <SkeletonText width="65%" />}
                    </td>
                  ))}
                </tr>
              )) : items.map((item) => {
                const rowId = getRowId(item);
                const opens = onRowClick && (canOpenRow?.(item) ?? true);
                return (
                  <tr
                    key={rowId}
                    data-record-id={rowId}
                    className={[
                      activeId === rowId && styles.active,
                      opens && styles.openable,
                    ].filter(Boolean).join(" ") || undefined}
                    onClick={opens ? (event) => {
                      if ((event.target as Element).closest(INTERACTIVE)) return;
                      onRowClick?.(item);
                    } : undefined}
                  >
                    {selection && (
                      <td className={styles.check}>
                        <Checkbox
                          id={`${id}-select-${rowId}`}
                          labelText={`Select ${getRowLabel(item)}`}
                          hideLabel
                          disabled={
                            checkDisabled ||
                            !workspace.canSelect(rowId) ||
                            !(selection.isSelectable?.(item) ?? true)
                          }
                          checked={workspace.isChecked(rowId)}
                          onChange={(_, { checked }) =>
                            workspace.toggle(rowId, checked)
                          }
                        />
                      </td>
                    )}
                    {columns.map((column) => (
                      <td
                        key={column.key}
                        className={column.numeric ? styles.numeric : undefined}
                      >
                        {column.render(item)}
                      </td>
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
        ) : (
          <div className={styles.empty}>
            <Catalog size={28} aria-hidden="true" />
            <h3>
              {error
                ? "Records unavailable"
                : unfilteredEmpty
                  ? unfilteredEmpty.title
                  : `No ${plural} found`}
            </h3>
            <p>
              {error
                ? "Retry loading this workspace."
                : unfilteredEmpty
                  ? unfilteredEmpty.description
                  : "Try changing the search or filters."}
            </p>
            {error ? (
              <Button kind="tertiary" onClick={() => void result.refetch()}>
                Retry
              </Button>
            ) : !unfilteredEmpty && (
              <Button
                kind="ghost"
                onClick={() => workspace.update({ q: "", filters: [] })}
              >
                Reset filters
              </Button>
            )}
          </div>
        )}
      </div>
      {result.isPending && previousTotal === null ? (
        <div className="firstout-loading-pagination" aria-hidden="true">
          <SkeletonText width="6rem" />
          <SkeletonText width="5rem" />
        </div>
      ) : <Pagination
        page={Math.floor(query.offset / query.limit) + 1}
        pageSize={query.limit}
        pageSizes={[...WORKSPACE_PAGE_SIZES]}
        totalItems={currentTotal ?? (result.isPending ? previousTotal ?? 0 : 0)}
        onChange={({ page, pageSize }) =>
          workspace.update(
            {
              limit: pageSize,
              offset: pageSize === query.limit ? (page - 1) * pageSize : 0,
            },
            true,
          )
        }
      />}
    </section>
  );
}
