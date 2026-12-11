"use client";

import { currentForWrite } from "@/lib/query-client";
import {
  Add,
  Archive,
  ArrowDown,
  ArrowUp,
  Catalog,
  Close,
  DocumentExport,
  Edit,
} from "@carbon/icons-react";
import {
  Button,
  Checkbox,
  InlineNotification,
  Modal,
  Pagination,
  SkeletonPlaceholder,
  SkeletonText,
  Tab,
  TabList,
  TabPanel,
  TabPanels,
  Tabs,
  Tag,
} from "@carbon/react";
import { Suspense, useEffect, useRef, useState, type PropsWithChildren, type ReactNode } from "react";
import { LoadingRegion } from "@/components/page-loading";
import { WorkspaceLoader } from "@/components/workspace-loader";
import { ApiError } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import {
  WORKSPACE_PAGE_SIZES,
  workspaceIdentity,
} from "@/lib/record-workspace";
import type { WorkspaceActionDefinition, RecordWorkspaceProps } from "./types";
import { useWorkspace } from "./use-workspace";
import { WorkspaceFilters } from "./workspace-filters";
import {
  WorkspaceBulkDialog,
  type WorkspaceOperation,
} from "./workspace-bulk-dialog";
import styles from "./record-workspace.module.css";

function WorkspaceInspector({ header, recordId, children }: PropsWithChildren<{
  header?: ReactNode;
  recordId?: string;
}>) {
  return (
    <aside
      className={header ? `${styles.inspector} ${styles.inspectorWithHeader}` : styles.inspector}
      aria-label="Selected record details"
    >
      {header ? (
        <>
          <div className={styles.inspectorHeader}>{header}</div>
          <div key={recordId} className={styles.inspectorScroll}>{children}</div>
        </>
      ) : children}
    </aside>
  );
}

export function RecordWorkspace<T extends { id: string }>(
  props: RecordWorkspaceProps<T>,
) {
  const { user, loading } = useAuth();
  if (loading) return <WorkspaceLoader />;
  if (!user)
    return (
      <InlineNotification
        kind="error"
        title="Sign in required"
        subtitle="Sign in to view this workspace."
        hideCloseButton
      />
    );
  return (
    <Suspense fallback={<WorkspaceLoader loop={false} />}>
      <WorkspaceContent
        key={`${workspaceIdentity(user)}:${props.adapter.resource}`}
        {...props}
      />
    </Suspense>
  );
}
function WorkspaceContent<T extends { id: string }>({
  adapter,
  refreshKey = 0,
  onCreate,
  createLabel,
  listTitle,
  onEdit,
  modalDetails = false,
  renderDetailsHeader,
  renderDetails,
  loadingDetails,
  headerActions,
  summary,
  renderSelectionActions,
  onExport,
  openRecord,
  children,
}: RecordWorkspaceProps<T>) {
  const workspace = useWorkspace(adapter, refreshKey);
  const { query, result, items } = workspace;
  const current = currentForWrite(result);
  const activeId = openRecord?.activeId;
  const active = openRecord
    ? items.find((item) => item.id === activeId)
    : modalDetails ? workspace.requestedRecord : workspace.active;
  const singlePane = modalDetails || Boolean(openRecord);
  // No-details mode: tell the page when its page of rows changes, and keep the open row in view.
  const onPageItems = useRef(openRecord?.onPageItems);
  useEffect(() => {
    onPageItems.current = openRecord?.onPageItems;
  });
  useEffect(() => {
    if (result.data) onPageItems.current?.(result.data.items);
  }, [result.data]);
  const tableScroll = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!activeId) return;
    tableScroll.current
      ?.querySelector(`tr[data-record-id="${CSS.escape(activeId)}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [activeId]);
  const [operation, setOperation] = useState<WorkspaceOperation | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [exporting, setExporting] = useState(false);
  const [previousTotal, setPreviousTotal] = useState<number | null>(null);
  const currentTotal = result.data?.total;
  if (currentTotal !== undefined && currentTotal !== previousTotal) {
    setPreviousTotal(currentTotal);
  }
  const archived = query.lifecycle === "archived";
  const plural = adapter.plural ?? adapter.title.toLowerCase();
  const bulkAvailable = result.data?.bulk_available === true;
  const actions = (adapter.actions ?? []).filter((action) =>
    archived
      ? !["edit", "archive", "disable", "pause"].includes(action.key)
      : !["restore", "enable", "resume"].includes(action.key),
  );
  const canBulkEdit =
    actions.some((action) => action.key === "edit") &&
    !!adapter.bulkFields?.length;
  const selectable = actions.length > 0 || !!renderSelectionActions;
  const allPageChecked =
    items.length > 0 && items.every((item) => workspace.isChecked(item.id));
  const somePageChecked = items.some((item) => workspace.isChecked(item.id));
  const start = (action: WorkspaceActionDefinition, single = false) => {
    if (!current) return;
    if (!bulkAvailable) {
      setNotice("Bulk actions unavailable. Contact your administrator.");
      return;
    }
    setOperation({
      action: action.key,
      label: action.label,
      count: single ? 1 : workspace.selectedCount,
      selection:
        single && active
          ? {
              ids: [active.id],
              revisions: {
                [active.id]: result.data?.revisions[active.id] ?? "",
              },
            }
          : workspace.selected,
    });
  };
  const error = result.error;
  return (
    <div className={styles.page}>
      <header className={`${styles.header}${modalDetails ? ` ${styles.modalDetailsHeader}` : ""}`}>
        <div>
          <h1>{adapter.title}</h1>
          <p>{adapter.description}</p>
        </div>
        <div className={styles.actions}>
          {headerActions}
          {onExport && (
            <Button
              kind="ghost"
              renderIcon={DocumentExport}
              disabled={exporting || result.isPending}
              onClick={() => {
                setExporting(true);
                Promise.resolve(onExport(query))
                  .catch((err: unknown) =>
                    setNotice(
                      err instanceof Error ? err.message : "Export failed.",
                    ),
                  )
                  .finally(() => setExporting(false));
              }}
            >
              {exporting ? "Exporting…" : "Export CSV"}
            </Button>
          )}
          {onCreate && !archived && (
            <Button renderIcon={Add} onClick={onCreate}>
              {createLabel ?? `New ${adapter.singular}`}
            </Button>
          )}
        </div>
      </header>
      {summary}
      {notice && (
        <InlineNotification
          kind="info"
          title="Workspace updated"
          subtitle={notice}
          onCloseButtonClick={() => setNotice(null)}
          lowContrast
        />
      )}
      <WorkspaceFilters
        resource={adapter.resource}
        fields={adapter.filters}
        query={query}
        search={workspace.search}
        onSearch={workspace.setSearch}
        update={workspace.update}
      />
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
      {workspace.selectionNotice && (
        <InlineNotification
          kind="info"
          title="Selection limit"
          subtitle={workspace.selectionNotice}
          hideCloseButton
          lowContrast
        />
      )}
      {result.data && !bulkAvailable && actions.length > 0 && (
        <p className={styles.configurationNotice}>
          Bulk actions unavailable. Contact your administrator.
        </p>
      )}
      {result.isPending && (
        <span className="firstout-sr-only" role="status">Loading {plural}…</span>
      )}
      <div className={singlePane ? styles.singlePane : styles.layout}>
        <section
          className={`${styles.list}${result.isPending ? " firstout-loading-motion" : ""}`}
          aria-label={`${adapter.title} list`}
          aria-busy={result.isFetching}
        >
          <div className={styles.listHeading}>
            <div>
              <h2>
                {listTitle ?? <>{archived ? (adapter.lifecycle?.archivedLabel ?? "Archived") : "All"} {plural}</>}
              </h2>
              {result.isPending ? (
                <SkeletonText width="6rem" aria-hidden="true" />
              ) : (
                <p role="status" aria-live="polite">
                  {!result.data ? "Records unavailable" : `${result.data.total} ${plural}${query.q || query.filters.length ? " match your filters" : ""}`}
                </p>
              )}
            </div>
          </div>
          {adapter.lifecycle && (
            <div
              className={styles.lifecycle}
              role="group"
              aria-label="Record status"
            >
              {([false, true] as const).map((inactive) => (
                <button
                  key={String(inactive)}
                  aria-pressed={archived === inactive}
                  onClick={() =>
                    workspace.update({
                      lifecycle: inactive ? "archived" : "active",
                    })
                  }
                >
                  {inactive
                    ? adapter.lifecycle?.archivedLabel
                    : adapter.lifecycle?.activeLabel}
                  {result.isPending ? (
                    <SkeletonPlaceholder aria-hidden="true" style={{ width: "1.5rem", height: "1.375rem" }} />
                  ) : (
                    <span>
                      {inactive
                        ? (result.data?.counts.archived ?? 0)
                        : (result.data?.counts.active ?? 0)}
                    </span>
                  )}
                </button>
              ))}
            </div>
          )}
          {workspace.selectedCount > 0 && (bulkAvailable || renderSelectionActions) && (
            <>
              <div
                className={styles.batch}
                role="region"
                aria-label="Bulk actions"
              >
                <strong>{workspace.selectedCount} selected</strong>
                {renderSelectionActions?.({ ids: workspace.selectedIds, query })}
                {canBulkEdit && bulkAvailable && !archived && (
                  <Button
                    kind="ghost"
                    size="sm"
                    renderIcon={Edit}
                    disabled={!current}
                    onClick={() => start({ key: "edit", label: "Edit" })}
                  >
                    Edit
                  </Button>
                )}
                {actions
                  .filter((action) => action.key !== "edit" && bulkAvailable)
                  .map((action) => (
                    <Button
                      key={action.key}
                      kind="ghost"
                      size="sm"
                      disabled={!current}
                      onClick={() => start(action)}
                    >
                      {action.label}
                    </Button>
                  ))}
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
                  workspace.selectedCount < (result.data?.total ?? 0) &&
                  (result.data?.selection_token ? (
                    <button onClick={workspace.selectAll}>
                      Select all {result.data.selection_count} matching
                    </button>
                  ) : (
                    <span>
                      Refine your filters to select all; maximum 500 records.
                    </span>
                  ))}
              </div>
            </>
          )}
          <div className={styles.tableScroll} ref={tableScroll}>
            {result.isPending || items.length ? (
              <table className={styles.table}>
                <thead>
                  <tr>
                    {selectable && (
                      <th className={styles.check}>
                        <Checkbox
                          id={`${adapter.resource}-select-page`}
                          labelText="Select records on this page"
                          hideLabel
                          disabled={(!bulkAvailable && !renderSelectionActions) || !current}
                          checked={allPageChecked}
                          indeterminate={somePageChecked && !allPageChecked}
                          onChange={(_, { checked }) =>
                            workspace.togglePage(checked)
                          }
                        />
                      </th>
                    )}
                    {adapter.columns.map((column) => (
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
                            onClick={() =>
                              workspace.update({
                                sort: {
                                  field: column.key,
                                  direction:
                                    query.sort.field === column.key &&
                                    query.sort.direction === "asc"
                                      ? "desc"
                                      : "asc",
                                },
                              })
                            }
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
                      {selectable && (
                        <td className={styles.check}>
                          <SkeletonPlaceholder style={{ width: "1rem", height: "1rem" }} />
                        </td>
                      )}
                      {adapter.columns.map((column, columnIndex) => (
                        <td key={column.key} className={column.numeric ? styles.numeric : undefined}>
                          {columnIndex === 0 ? (
                            <div className={styles.record}>
                              <SkeletonPlaceholder style={{ width: "2rem", height: "2rem", flex: "0 0 auto" }} />
                              <div className={styles.loadingIdentity}>
                                <SkeletonText width="65%" />
                                {adapter.getSubtitle && <SkeletonText width="45%" />}
                              </div>
                            </div>
                          ) : (
                            <SkeletonText width="65%" />
                          )}
                        </td>
                      ))}
                    </tr>
                  )) : items.map((item) => (
                    <tr
                      key={item.id}
                      data-record-id={item.id}
                      className={
                        active?.id === item.id ? styles.active : undefined
                      }
                    >
                      {selectable && (
                        <td className={styles.check}>
                          <Checkbox
                            id={`${adapter.resource}-select-${item.id}`}
                            labelText={`Select ${adapter.getTitle(item)}`}
                            hideLabel
                            disabled={
                              (!bulkAvailable && !renderSelectionActions) || !current || !workspace.canSelect(item.id)
                            }
                            checked={workspace.isChecked(item.id)}
                            onChange={(_, { checked }) =>
                              workspace.toggle(item.id, checked)
                            }
                          />
                        </td>
                      )}
                      {adapter.columns.map((column, index) => (
                        <td
                          key={column.key}
                          className={
                            column.numeric ? styles.numeric : undefined
                          }
                        >
                          {index === 0 ? (
                            <button
                              className={styles.record}
                              aria-current={
                                active?.id === item.id ? "true" : undefined
                              }
                              aria-haspopup={modalDetails ? "dialog" : undefined}
                              onClick={() => (openRecord ? openRecord.onOpen(item, items) : workspace.focus(item.id))}
                            >
                              <span
                                className={styles.avatar}
                                aria-hidden="true"
                              >
                                {adapter.renderAvatar?.(item) ?? adapter
                                  .getTitle(item)
                                  .split(" ")
                                  .slice(0, 2)
                                  .map((part) => part[0])
                                  .join("")}
                              </span>
                              <span>
                                <strong>{column.render(item)}</strong>
                                {adapter.getSubtitle && (
                                  <small>{adapter.getSubtitle(item)}</small>
                                )}
                              </span>
                            </button>
                          ) : (
                            column.render(item)
                          )}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <div className={styles.empty}>
                <Catalog size={28} aria-hidden="true" />
                <h3>
                  {result.isPending
                    ? "Loading records…"
                    : error
                      ? "Records unavailable"
                      : `No ${plural} found`}
                </h3>
                <p>
                  {error
                    ? "Retry loading this workspace."
                    : "Try changing the search or filters."}
                </p>
                {error ? (
                  <Button kind="tertiary" onClick={() => void result.refetch()}>
                    Retry
                  </Button>
                ) : (
                  !result.isPending && (
                    <Button
                      kind="ghost"
                      onClick={() => workspace.update({ q: "", filters: [] })}
                    >
                      Reset filters
                    </Button>
                  )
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
            pageSizes={WORKSPACE_PAGE_SIZES}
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
        {!singlePane && <WorkspaceInspector
          header={active && renderDetailsHeader?.(active)}
          recordId={active?.id}
        >
          {result.isPending ? (
            <LoadingRegion label={`Loading ${adapter.singular} details…`} announce={false}>
              <div className={styles.inspectorLabel}>
                {adapter.singular} details
                <SkeletonPlaceholder aria-hidden="true" style={{ width: "3.5rem", height: "1.5rem" }} />
              </div>
              <div className={styles.identity} aria-hidden="true">
                <SkeletonPlaceholder style={{ width: "4rem", height: "4rem", flex: "0 0 auto" }} />
                <div className={styles.loadingIdentity}>
                  <SkeletonText heading width="75%" />
                  {adapter.getSubtitle && <SkeletonText width="55%" />}
                </div>
              </div>
              <div className={styles.detailBody}>
                {loadingDetails ? (
                  <>
                    <Tabs>
                      <TabList aria-label={`${adapter.singular} detail sections`}>
                        {loadingDetails.tabs.map((tab) => <Tab disabled key={tab}>{tab}</Tab>)}
                      </TabList>
                      <TabPanels>
                        <TabPanel>
                          <dl className={styles.details}>
                            {loadingDetails.fields.map((field) => (
                              <div key={field}>
                                <dt>{field}</dt>
                                <dd aria-hidden="true"><SkeletonText width="55%" /></dd>
                              </div>
                            ))}
                          </dl>
                        </TabPanel>
                        {loadingDetails.tabs.slice(1).map((tab) => <TabPanel key={tab} />)}
                      </TabPanels>
                    </Tabs>
                  </>
                ) : <SkeletonText paragraph lineCount={3} aria-hidden="true" />}
              </div>
              {actions.length > 0 && (
                <div className={styles.inspectorActions} aria-hidden="true">
                  <SkeletonPlaceholder style={{ width: "7.5rem", height: "2.75rem" }} />
                </div>
              )}
            </LoadingRegion>
          ) : active ? (
            <>
              <div className={styles.inspectorLabel}>
                {adapter.singular} details
                <Tag size="sm" type="gray">
                  {archived
                    ? (adapter.lifecycle?.archivedLabel ?? "Archived")
                    : "Selected"}
                </Tag>
              </div>
              <div className={styles.identity}>
                <span className={styles.avatar} aria-hidden="true">
                  {adapter.renderAvatar?.(active) ?? adapter
                    .getTitle(active)
                    .split(" ")
                    .slice(0, 2)
                    .map((part) => part[0])
                    .join("")}
                </span>
                <div>
                  <h2>{adapter.getTitle(active)}</h2>
                  {adapter.getSubtitle && <p>{adapter.getSubtitle(active)}</p>}
                </div>
              </div>
              <div className={styles.detailBody}>
                {renderDetails?.(active, { reload: workspace.reload, archived, current })}
              </div>
              <div className={styles.inspectorActions}>
                {actions
                  .filter((action) => action.key !== "edit")
                  .map((action) => (
                    <Button
                      key={action.key}
                      kind={action.danger ? "danger--tertiary" : "tertiary"}
                      size="sm"
                      disabled={!bulkAvailable || !current}
                      renderIcon={
                        action.key === "archive" ? Archive : undefined
                      }
                      onClick={() => start(action, true)}
                    >
                      {action.label}
                    </Button>
                  ))}
                {onEdit &&
                  (adapter.canEdit ? adapter.canEdit(active) : !archived) && (
                    <Button
                      size="sm"
                      renderIcon={Edit}
                      disabled={!current}
                      onClick={() => onEdit(active)}
                    >
                      Edit {adapter.singular}
                    </Button>
                  )}
              </div>
            </>
          ) : (
            <div className={styles.empty}>
              {workspace.missingRecord ? (
                <>
                  <h3>That {adapter.singular} isn&apos;t on this page</h3>
                  <p>Search for it or change the filters.</p>
                </>
              ) : (
                <>
                  <h3>Select a record</h3>
                  <p>Its details will appear here.</p>
                </>
              )}
            </div>
          )}
        </WorkspaceInspector>}
      </div>
      {modalDetails && active && !operation && (
        <Modal
          open
          passiveModal
          hasScrollingContent
          modalHeading={adapter.getTitle(active)}
          modalLabel={adapter.getSubtitle?.(active)}
          onRequestClose={() => workspace.focus()}
        >
          {renderDetails?.(active, { reload: workspace.reload, archived, current })}
          <div className={styles.modalDetailActions}>
            {actions.filter((action) => action.key !== "edit" && (!adapter.canEdit || adapter.canEdit(active))).map((action) => (
              <Button key={action.key} size="sm" kind={action.danger ? "danger--tertiary" : "tertiary"}
                disabled={!bulkAvailable || !current} onClick={() => start(action, true)}>
                {action.label}
              </Button>
            ))}
            {onEdit && (adapter.canEdit ? adapter.canEdit(active) : !archived) && (
              <Button size="sm" renderIcon={Edit} disabled={!current} onClick={() => { workspace.focus(); onEdit(active); }}>
                Edit {adapter.singular}
              </Button>
            )}
          </div>
        </Modal>
      )}
      {operation && (
        <WorkspaceBulkDialog
          key={JSON.stringify(operation)}
          resource={adapter.resource}
          operation={operation}
          disabled={!current}
          fields={adapter.bulkFields ?? []}
          onClose={() => setOperation(null)}
          onComplete={(message) => {
            setNotice(message);
            // Every action but edit moves records out of this lifecycle, so the pane must not keep
            // asking for one that has left the list ("isn't on this page" would be wrong).
            if (modalDetails || operation.action !== "edit") workspace.focus();
            workspace.reload();
          }}
        />
      )}
      {children}
    </div>
  );
}
