import { QueryCache, QueryClient, type QueryKey, type UseQueryResult } from "@tanstack/react-query";

import { ApiError } from "@/lib/api";

/** A 4xx is the server's answer (denied, missing, invalid); asking again cannot change it. */
export function shouldRetry(failureCount: number, error: unknown): boolean {
  if (error instanceof ApiError && error.status >= 400 && error.status < 500) return false;
  // ponytail: one retry for network/5xx keeps the error state fast; raise if flaky links need more.
  return failureCount < 1;
}

export function isAccessDenied(error: unknown): error is ApiError {
  return error instanceof ApiError && (error.status === 401 || error.status === 403);
}

/** A cached result stays readable after a failed or offline-paused refresh. */
export function currentForWrite(query: Pick<UseQueryResult, "isSuccess" | "fetchStatus" | "isPlaceholderData">): boolean {
  return query.isSuccess && query.fetchStatus === "idle" && !query.isPlaceholderData;
}

/** Recheck a query at submission time when a confirmation holds the original click handler. */
export function getCurrentQueryData<T>(client: QueryClient, queryKey: QueryKey): T | undefined {
  const state = client.getQueryState<T>(queryKey);
  if (state?.status === "success" && state.fetchStatus === "idle" && !state.isInvalidated) {
    return state.data;
  }
}

/**
 * The one server-state cache. One per signed-in session and organisation (see StaffProvider).
 * Screens show data they already have while it refreshes: a skeleton only on `isPending`, the
 * previous page in `StaleRows`, and a successful current read before edits based on the record.
 */
export function createQueryClient(refreshIdentity?: () => Promise<void>): QueryClient {
  let refreshing: Promise<void> | undefined;
  const denied = new WeakMap<object, number>();
  const cache = new QueryCache({
    onSuccess: (_data, query) => { denied.delete(query); },
    onError: (error, query) => {
      if (!isAccessDenied(error)) return;
      // A filtered or paginated copy of the same protected resource is sensitive too.
      const resource = query.queryKey[0] === "record-workspace"
        ? query.queryKey.slice(0, 3) : query.queryKey.slice(0, 1);
      const affected = error.status === 401 ? cache.getAll() : cache.findAll({ queryKey: resource });
      for (const entry of affected) {
        if (entry !== query) void entry.cancel({ silent: true });
        // Keep the denial visible to mounted observers. Removing an observed query would
        // leave its observer holding the old result and a remount could restart the request.
        entry.setState({ data: undefined, dataUpdatedAt: 0, status: "error", error, fetchStatus: "idle" });
      }
      if (denied.get(query) !== error.status && refreshIdentity && !refreshing) {
        refreshing = refreshIdentity().finally(() => { refreshing = undefined; });
      }
      denied.set(query, error.status);
    },
  });
  return new QueryClient({
    queryCache: cache,
    defaultOptions: {
      // Back office: staff switch windows constantly; pages reload on mount and after their own writes.
      queries: { retry: shouldRetry, refetchOnWindowFocus: false },
      // Never re-send a write on its own.
      mutations: { retry: false },
    },
  });
}
