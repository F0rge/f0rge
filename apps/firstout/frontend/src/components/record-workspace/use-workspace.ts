"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useAuth } from "@/lib/auth";
import { currentForWrite } from "@/lib/query-client";
import {
  queryWorkspace,
  type WorkspacePage,
  type WorkspaceQuery,
  type WorkspaceResource,
  type WorkspaceSelection,
} from "@/lib/record-workspace-api";
import {
  applyWorkspaceQuery,
  mergeWorkspaceSearch,
  readWorkspaceQuery,
  selectionContext,
  workspaceActiveRecord,
  workspaceIdentity,
  workspaceStateForKey,
  type WorkspaceFieldType,
  type WorkspacePageSize,
} from "@/lib/record-workspace";

interface SelectionState {
  context: string;
  ids: Set<string>;
  revisions: Record<string, string>;
  token?: string;
  count: number;
  excluded: Set<string>;
}
function emptySelection(context: string): SelectionState {
  return {
    context,
    ids: new Set(),
    revisions: {},
    count: 0,
    excluded: new Set(),
  };
}
/** Rows the page already holds; the workspace query runs on them in the browser. */
export interface WorkspaceRows<T> {
  rows: readonly T[] | undefined;
  loading: boolean;
  error: Error | null | undefined;
  onRetry: () => void;
  fields: readonly WorkspaceFieldType[];
  getValue?: (row: T, field: string) => unknown;
}
export interface WorkspaceOptions<T> {
  /** Names the selection context and, for a server source, the queried resource. */
  key: string;
  defaultSort?: string;
  /** The page size when the URL names none; 25 by default. */
  defaultPageSize?: WorkspacePageSize;
  /**
   * Where the query lives: "" (the default) is today's unprefixed URL keys, "orders" writes
   * `orders.q`, `orders.sort`… and null keeps it in component state, off the URL.
   */
  urlPrefix?: string | null;
  refreshKey?: number;
  /** Defaults to `row.id`. */
  getRowId?: (row: T) => string;
  isSelectable?: (row: T) => boolean;
  /** Server source: POST /record-workspaces/{resource}/query. */
  resource?: WorkspaceResource;
  projection?: WorkspaceQuery["projection"];
  /** Browser source: ignored when `resource` is set. */
  rows?: WorkspaceRows<T>;
  /**
   * The fields this list can sort by. A URL naming any other (a stale bookmark, a typo) uses
   * `defaultSort` instead, so the list never gets stuck on an "Unsupported sort field" error.
   */
  sortFields?: readonly string[];
}
/** What the list shows, from the API or from the browser engine. */
export interface WorkspaceResult<T> {
  data?: WorkspacePage<T>;
  isPending: boolean;
  isFetching: boolean;
  error: Error | null;
  refetch: () => unknown;
}
// Server selections are signed batches, capped by the API.
const SERVER_SELECTION_LIMIT = 500;
const rowId = (row: unknown) => (row as { id: string }).id;

export type Workspace<T> = ReturnType<typeof useWorkspace<T>>;

export function useWorkspace<T>(options: WorkspaceOptions<T>) {
  const {
    key,
    defaultSort,
    defaultPageSize,
    urlPrefix = "",
    refreshKey = 0,
    getRowId = rowId,
    isSelectable,
    resource,
    projection,
    sortFields,
  } = options;
  const source = resource ? undefined : options.rows;
  const { user } = useAuth();
  const urlParams = useSearchParams();
  const [localSearch, setLocalSearch] = useState("");
  const params = useMemo(
    () => (urlPrefix === null ? new URLSearchParams(localSearch) : urlParams),
    [urlPrefix, localSearch, urlParams],
  );
  const prefix = urlPrefix ?? "";
  const pathname = usePathname();
  const router = useRouter();
  const client = useQueryClient();
  const sortKey = sortFields?.join("\n");
  const query = useMemo(() => {
    const read = readWorkspaceQuery(params, defaultSort, prefix, defaultPageSize);
    const allowed = sortKey?.split("\n");
    const sort =
      allowed && !allowed.includes(read.sort.field)
        ? readWorkspaceQuery(new URLSearchParams(), defaultSort, prefix, defaultPageSize).sort
        : read.sort;
    return {
      ...read,
      sort,
      ...(resource === "price-lists" ? { include_items: false } : {}),
    };
  }, [params, defaultSort, prefix, defaultPageSize, resource, sortKey]);
  const identity = workspaceIdentity(user);
  const context = selectionContext(query, identity, key);
  const [selectionState, setSelection] = useState<SelectionState>(() =>
    emptySelection(context),
  );
  const selection =
    selectionState.context === context
      ? selectionState
      : emptySelection(context);
  if (selectionState.context !== context) setSelection(selection);
  const [selectionNotice, setSelectionNotice] = useState<{
    context: string;
    message: string;
  } | null>(null);
  if (selectionNotice && selectionNotice.context !== context)
    setSelectionNotice(null);
  const [searchState, setSearchState] = useState({
    key: query.q,
    value: query.q,
  });
  const currentSearch = workspaceStateForKey(searchState, {
    key: query.q,
    value: query.q,
  });
  if (searchState.key !== query.q) setSearchState(currentSearch);
  const search = currentSearch.value;
  const write = useCallback(
    (next: WorkspaceQuery, record?: string | null) => {
      const search = mergeWorkspaceSearch(params, next, prefix, record);
      if (urlPrefix === null) setLocalSearch(search);
      // Other tables' keys, the shell SKU panel (?sku, &skuView) and page params stay as they are.
      else router.replace(`${pathname}?${search}`, { scroll: false });
    },
    [params, prefix, urlPrefix, pathname, router],
  );
  const update = useCallback(
    (patch: Partial<WorkspaceQuery>, keepPage = false) => {
      const next = {
        ...query,
        ...patch,
        offset: keepPage ? (patch.offset ?? query.offset) : 0,
      };
      // On the unprefixed RecordWorkspace URL, `?record=` belongs to the list and a new view drops it.
      write(next, prefix ? undefined : null);
    },
    [query, write, prefix],
  );
  useEffect(() => {
    if (search.trim() === query.q) return;
    const timer = window.setTimeout(() => update({ q: search.trim() }), 300);
    return () => window.clearTimeout(timer);
  }, [query.q, search, update]);
  // Exports and label printing still use the full workspace query.
  const rowQuery = projection ? { ...query, projection } : query;
  const server = useQuery({
    queryKey: ["record-workspace", identity, resource, rowQuery, refreshKey],
    queryFn: ({ signal }) => queryWorkspace<T>(resource!, rowQuery, signal),
    enabled: !!user && !!resource,
    retry: false,
  });
  const local = useMemo(() => {
    if (!source?.rows) return null;
    try {
      const page = applyWorkspaceQuery(source.rows, source.fields, query, getRowId, source.getValue);
      return { page, error: null };
    } catch (error) {
      return { page: null, error: error instanceof Error ? error : new Error(String(error)) };
    }
  }, [source?.rows, source?.fields, source?.getValue, query, getRowId]);
  const localData = useMemo((): WorkspacePage<T> | undefined => {
    if (!local?.page) return undefined;
    const { items, total, matching } = local.page;
    const ids = (isSelectable ? matching.filter(isSelectable) : matching).map(getRowId);
    return {
      items,
      total,
      counts: { active: total, archived: 0 },
      revisions: {},
      selection_token: null,
      selection_count: ids.length,
      selection_ids: ids,
      bulk_available: false,
    };
  }, [local, isSelectable, getRowId]);
  const result: WorkspaceResult<T> = source
    ? {
        data: localData,
        isPending: source.loading && !source.rows,
        isFetching: source.loading,
        error: source.error ?? local?.error ?? null,
        refetch: source.onRetry,
      }
    : server;
  const current = source
    ? Boolean(localData) && !source.loading && !source.error
    : currentForWrite(server);
  useEffect(() => {
    if (!result.data || query.offset < result.data.total || query.offset === 0)
      return;
    update(
      {
        offset:
          Math.max(0, Math.ceil(result.data.total / query.limit) - 1) *
          query.limit,
      },
      true,
    );
  }, [result.data, query.offset, query.limit, update]);
  const items = result.data?.items ?? [];
  const recordId = prefix ? null : params.get("record");
  const requestedRecord = items.find((item) => getRowId(item) === recordId);
  const active = workspaceActiveRecord(items, recordId, getRowId);
  // `?record=` names a record the loaded page does not hold.
  const missingRecord = Boolean(recordId && result.data && !requestedRecord);
  /** RecordWorkspace's selected row (`?record=`); unprefixed URLs only. */
  const focus = (id?: string) => write(query, id ?? null);
  const limit = source ? Infinity : SERVER_SELECTION_LIMIT;
  const isChecked = (id: string) =>
    selection.token
      ? selection.ids.has(id) && !selection.excluded.has(id)
      : selection.ids.has(id);
  const canSelect = (id: string) => !selection.token || selection.ids.has(id);
  const selectedCount = selection.token
    ? selection.count - selection.excluded.size
    : selection.ids.size;
  const clearSelection = () => {
    setSelection(emptySelection(context));
    setSelectionNotice(null);
  };
  const toggle = (id: string, checked: boolean) => {
    const next = {
      ...selection,
      ids: new Set(selection.ids),
      excluded: new Set(selection.excluded),
      revisions: { ...selection.revisions },
    };
    if (next.token) {
      if (!next.ids.has(id)) return;
      if (checked) next.excluded.delete(id);
      else next.excluded.add(id);
    } else if (checked) {
      if (next.ids.size >= limit && !next.ids.has(id)) {
        setSelectionNotice({
          context,
          message:
            "A batch can contain at most 500 records. Refine your selection.",
        });
        return;
      }
      next.ids.add(id);
      next.revisions[id] = result.data?.revisions[id] ?? "";
    } else {
      next.ids.delete(id);
      delete next.revisions[id];
    }
    setSelection(next);
  };
  const togglePage = (checked: boolean, ids = items.map(getRowId)) => {
    const next = {
      ...selection,
      ids: new Set(selection.ids),
      excluded: new Set(selection.excluded),
      revisions: { ...selection.revisions },
    };
    for (const id of ids) {
      if (next.token) {
        if (!next.ids.has(id)) continue;
        if (checked) next.excluded.delete(id);
        else next.excluded.add(id);
      } else if (checked) {
        if (next.ids.size >= limit && !next.ids.has(id)) {
          setSelectionNotice({
            context,
            message:
              "Only the first 500 records were selected. A batch can contain at most 500 records.",
          });
          continue;
        }
        next.ids.add(id);
        next.revisions[id] = result.data?.revisions[id] ?? "";
      } else {
        next.ids.delete(id);
        delete next.revisions[id];
      }
    }
    setSelection(next);
  };
  // The API freezes a signed snapshot of the matches; rows in the browser are simply all selected.
  const canSelectAll = Boolean(result.data?.selection_token) || (!!source && !!result.data);
  const selectAll = () => {
    if (result.data?.selection_token)
      setSelection({
        ...emptySelection(context),
        token: result.data.selection_token,
        count: result.data.selection_count,
        ids: new Set(result.data.selection_ids),
      });
    else if (source && result.data)
      setSelection({ ...emptySelection(context), ids: new Set(result.data.selection_ids) });
  };
  const selected: WorkspaceSelection = selection.token
    ? {
        selection_token: selection.token,
        excluded_ids: [...selection.excluded],
      }
    : { ids: [...selection.ids], revisions: selection.revisions };
  const selectedIds = [...selection.ids].filter((id) => !selection.excluded.has(id));
  /** Selected rows the page holds: every one for rows in the browser, this page's for the API. */
  const selectedRows = (source?.rows ?? items).filter((row) => isChecked(getRowId(row)));
  const reload = () => {
    clearSelection();
    if (!resource) return;
    void client.invalidateQueries({
      queryKey: ["record-workspace", identity, resource],
    });
    // Resource names match the reference keys in lib/queries ("skus", "customers", ...),
    // so editors stop showing an archived or edited record.
    void client.invalidateQueries({ queryKey: [resource] });
  };
  return {
    query,
    update: (patch: Partial<WorkspaceQuery>, keepPage = false) => {
      // Reset also cancels a typed search before its debounce reaches the URL.
      if (patch.q === "") setSearchState({ key: query.q, value: "" });
      update(patch, keepPage);
    },
    search,
    setSearch: (value: string) => setSearchState({ key: query.q, value }),
    result,
    current,
    items,
    getRowId,
    active,
    requestedRecord,
    missingRecord,
    focus,
    selected,
    selectedCount,
    selectedIds,
    selectedRows,
    isChecked,
    canSelect,
    toggle,
    togglePage,
    canSelectAll,
    selectAll,
    clearSelection,
    reload,
    identity,
    selectionNotice:
      selectionNotice?.context === context ? selectionNotice.message : null,
  };
}
