"use client";

import { keepPreviousData, useMutation, useMutationState, useQuery, useQueryClient } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";

import { canViewCostAudit, getHomePerformance, apiFetch, type HomePerformance } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import type { components } from "@/lib/generated/api-schema";
import { DEFAULT_RUNNING_LOW, type HomeLayout, type RunningLowRule } from "./contract";

type Schema = components["schemas"];

// ---------- period and location for the sales widgets ----------
interface HomePeriod { days: 7 | 30; setDays: (days: 7 | 30) => void; locationId: string; setLocationId: (id: string) => void }
const PeriodContext = createContext<HomePeriod | null>(null);
export function HomePeriodProvider({ children }: { children: ReactNode }) {
  const [days, setDays] = useState<7 | 30>(30);
  const [locationId, setLocationId] = useState("");
  const value = useMemo(() => ({ days, setDays, locationId, setLocationId }), [days, locationId]);
  return <PeriodContext.Provider value={value}>{children}</PeriodContext.Provider>;
}
export function useHomePeriod() {
  const value = useContext(PeriodContext);
  if (!value) throw new Error("useHomePeriod needs HomePeriodProvider");
  return value;
}

// ---------- one read per widget ----------
const read = <T,>(path: string) => ({ signal }: { signal: AbortSignal }) => apiFetch<T>(`/home/${path}`, { signal });

export const useNeedsOrdering = () => useQuery({ queryKey: ["home-needs-ordering"], queryFn: read<Schema["HomeNeedsOrderingResponse"]>("needs-ordering") });
export const useOrdersInProgress = () => useQuery({ queryKey: ["home-orders-in-progress"], queryFn: read<Schema["HomeOrdersInProgressResponse"]>("orders-in-progress") });
export const useArriving = () => useQuery({ queryKey: ["home-arriving"], queryFn: read<Schema["HomeArrivingResponse"]>("arriving") });
export const useStockAge = () => useQuery({ queryKey: ["home-stock-age"], queryFn: read<Schema["HomeStockAgeResponse"]>("stock-age") });
export const useOwed = () => useQuery({ queryKey: ["home-owed"], queryFn: read<Schema["HomeOwedResponse"]>("owed") });
export const useBillsToPay = () => useQuery({ queryKey: ["home-bills-to-pay"], queryFn: read<Schema["HomeBillsResponse"]>("bills-to-pay") });
export const useCash = () => useQuery({ queryKey: ["home-cash"], queryFn: read<Schema["HomeCashResponse"]>("cash") });

export function useRunningLow() {
  const { rule, ready } = useRunningLowRule();
  const params = new URLSearchParams({
    max_on_hand: String(rule.max_on_hand), days: String(rule.days), include_do_not_reorder: String(rule.include_do_not_reorder),
  });
  return useQuery({
    queryKey: ["home-running-low", rule.max_on_hand, rule.days, rule.include_do_not_reorder], enabled: ready,
    placeholderData: keepPreviousData, queryFn: read<Schema["HomeRunningLowResponse"]>(`running-low?${params}`),
  });
}
export function useBestSellers() {
  const { days, locationId } = useHomePeriod();
  const params = new URLSearchParams({ days: String(days), ...(locationId ? { location_id: locationId } : {}) });
  return useQuery({
    queryKey: ["home-best-sellers", days, locationId], placeholderData: keepPreviousData,
    queryFn: read<Schema["HomeBestSellersResponse"]>(`best-sellers?${params}`),
  });
}
export function useHomePerformance() {
  const { days, locationId } = useHomePeriod();
  const { user } = useAuth();
  const canViewCost = canViewCostAudit(user);
  const query = useQuery<HomePerformance>({
    // The response can include cost information. Discard inactive location and period copies.
    gcTime: 0, queryKey: ["home-performance", days, locationId, canViewCost], placeholderData: keepPreviousData,
    queryFn: ({ signal }) => getHomePerformance(days, locationId, signal),
  });
  return { ...query, margin: canViewCost && Boolean(query.data?.can_view_margin) };
}

// ---------- each person's saved page ----------
const LAYOUT_KEY = ["home-layout"];
/**
 * The page saved for the signed-in person. `save` shows the change at once and sends it; saves run one after
 * another, so the last change wins. A failed save puts back what the server has and sets `saveFailed`.
 */
export function useHomeLayout() {
  const client = useQueryClient();
  // After a failed read, a widget that mounts with the default page must not ask again: that would put the page back in
  // loading, unmount the widget and repeat. Try again (refetch) still asks.
  const query = useQuery({ queryKey: LAYOUT_KEY, queryFn: read<HomeLayout>("layout"), staleTime: Infinity, retryOnMount: false });
  // Read from the cache, so a failed save shows on the page whichever widget sent it.
  const saves = useMutationState({ filters: { mutationKey: LAYOUT_KEY }, select: (m) => m.state });
  const lastSave = saves.at(-1);
  const mutation = useMutation({
    mutationKey: LAYOUT_KEY, scope: { id: "home-layout" },
    mutationFn: (layout: HomeLayout) => apiFetch<HomeLayout>("/home/layout", { method: "PUT", body: JSON.stringify(layout) }),
    onError: () => client.invalidateQueries({ queryKey: LAYOUT_KEY }),
  });
  const { mutate } = mutation;
  const save = useCallback((patch: Partial<HomeLayout>) => {
    const current = client.getQueryData<HomeLayout>(LAYOUT_KEY);
    if (!current) return;
    const next = { ...current, ...patch };
    client.setQueryData(LAYOUT_KEY, next);
    mutate(next);
  }, [client, mutate]);
  return { layout: query.data, isPending: query.isPending, isError: query.isError, refetch: query.refetch, save,
    // A new number for each failed save, so a second failure is told again.
    failedSave: lastSave?.status === "error" ? lastSave.submittedAt : null };
}
export function useRunningLowRule() {
  const { layout, isError, save, failedSave } = useHomeLayout();
  return {
    rule: layout?.running_low ?? DEFAULT_RUNNING_LOW,
    // Without the saved page the default rule still answers.
    ready: Boolean(layout) || isError,
    /** Only a page that loaded can be changed, or the save would overwrite it. */
    canSave: Boolean(layout),
    saveFailed: failedSave !== null,
    setRule: useCallback((running_low: RunningLowRule) => save({ running_low }), [save]),
  };
}
