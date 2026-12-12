"use client";

import { formatDateTime } from "@/lib/dates";
import { isAccessDenied } from "@/lib/query-client";
import { PageLoading } from "@/components/page-loading";
import { Button, InlineNotification, Select, SelectItem, Stack } from "@carbon/react";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

import {
  ApiError,
  STOCKTAKE_STATUS_LABELS,
  canReceive,
  getStocktake,
  isActiveLocation,
  listStocktakes,
  startStocktake,
  type Location,
  type Stocktake,
  type StocktakeLine,
  type StocktakeSummary,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { useCategories } from "@/components/catalogue-lists/hooks";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import { rowOptions } from "@/lib/record-workspace";

import { StocktakeSession } from "./stocktake-session";

/** Completed and cancelled stocktakes. Context: the same rows, for the location options. */
const HistoryTable = createWorkspaceTable<StocktakeSummary, readonly StocktakeSummary[]>({
  // The count table on this page uses `count.`.
  id: "stocktake-history",
  title: "History",
  plural: "stocktakes",
  singular: "stocktake",
  source: { kind: "rows" },
  defaultSort: "-started_at",
  getRowId: (entry) => entry.id,
  getRowLabel: (entry) => `${entry.location_name} ${formatDateTime(entry.started_at)}`,
  searchPlaceholder: "Search by location or category",
  empty: { title: "No stocktakes", description: "No completed or cancelled stocktakes yet." },
  fields: (rows): WorkspaceField[] => [
    {
      key: "location_name", label: "Location", type: "enum", quick: true, allLabel: "All locations",
      options: rowOptions(rows, (entry) => entry.location_name),
    },
    { key: "category", label: "Category", type: "text", nullable: true },
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: (["completed", "cancelled"] as const).map((value) => ({ value, label: STOCKTAKE_STATUS_LABELS[value] })),
    },
    { key: "started_at", label: "Started", type: "date" },
    { key: "completed_at", label: "Completed", type: "date", nullable: true },
  ],
  columns: [
    { key: "location_name", label: "Location", sortable: true, render: (entry) => entry.location_name },
    { key: "category", label: "Category", sortable: true, render: (entry) => entry.category ?? "All" },
    { key: "status", label: "Status", sortable: true, render: (entry) => STOCKTAKE_STATUS_LABELS[entry.status] },
    { key: "started_at", label: "Started", sortable: true, render: (entry) => formatDateTime(entry.started_at) },
    { key: "completed_at", label: "Completed", sortable: true, render: (entry) => formatDateTime(entry.completed_at) },
  ],
});

export default function StocktakesPage() {
  const { user, refreshUser } = useAuth();
  const signedIn = Boolean(user);
  const canMutate = canReceive(user);
  const client = useQueryClient();
  const [stocktakes, setStocktakes] = useState<StocktakeSummary[]>([]);
  const [locations, setLocations] = useState<Location[]>([]);
  const [active, setActive] = useState<Stocktake | null>(null);
  const [locationId, setLocationId] = useState("");
  const [category, setCategory] = useState("");
  // Counts are by top-level category; the server matches the SKUs' category name.
  const categoryTree = useCategories("active");
  const categories = categoryTree.data?.categories ?? [];
  const [loading, setLoading] = useState(true);
  const [current, setCurrent] = useState(false);
  const loadSequence = useRef(0);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const sessionDismissedRef = useRef(false);

  const load = useCallback(async () => {
    const sequence = ++loadSequence.current;
    setCurrent(false);
    setError(null);
    try {
      const [summaryData, locationData] = await Promise.all([listStocktakes(), client.fetchQuery(referenceQueries.locations)]);
      const summary = summaryData.find((entry) => entry.status === "in_progress");
      const next = summary && !sessionDismissedRef.current ? await getStocktake(summary.id) : null;
      if (sequence !== loadSequence.current) return;
      setStocktakes(summaryData);
      setLocations(locationData.filter(isActiveLocation));
      setActive(sessionDismissedRef.current ? null : next);
      if (!summary) sessionDismissedRef.current = false;
      setCurrent(true);
    } catch (err) {
      if (sequence !== loadSequence.current) return;
      if (isAccessDenied(err)) {
        setStocktakes([]);
        setLocations([]);
        setActive(null);
        void refreshUser();
      }
      setError(err instanceof Error ? err.message : "Failed to load stocktakes.");
    } finally {
      if (sequence === loadSequence.current) setLoading(false);
    }
  }, [client, refreshUser]);

  useEffect(() => {
    if (signedIn) {
      void load();
    }
  }, [signedIn, load]);

  const inProgress = stocktakes.filter((entry) => entry.status === "in_progress");
  const history = stocktakes.filter((entry) => entry.status !== "in_progress");
  // The last load failed (not a failed start): the history table shows the error, not "No stocktakes".
  const loadError = !loading && !current && error ? new Error(error) : null;

  async function handleStart() {
    if (!current || !canMutate || !locationId) {
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      await startStocktake({ location_id: locationId, category });
      setLocationId("");
      setCategory("");
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        setError(err.message);
        await load();
      } else {
        setError(err instanceof Error ? err.message : "Failed to start stocktake.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  function handleLinePatched(line: StocktakeLine) {
    setActive((current) => {
      if (!current) {
        return current;
      }
      return {
        ...current,
        lines: current.lines.map((entry) => (entry.id === line.id ? line : entry)),
      };
    });
  }

  return (
    <Stack gap={6}>
      {error ? (
        <>
          <InlineNotification
            kind="error"
            title="Error"
            subtitle={error}
            onCloseButtonClick={() => setError(null)}
            lowContrast
          />
          {!current && !loading && <Button kind="ghost" size="sm" onClick={() => void load()}>Retry</Button>}
        </>
      ) : null}

      {loading ? (
        <Stack gap={6}>
          <div>
            <h1 className="cds--type-productive-heading-04">Stocktakes</h1>
            <p className="cds--type-body-01">
              Count on-hand stock for one location. Choose a category to count only those SKUs.
            </p>
          </div>
          {canMutate ? (
            <PageLoading kind="form" label="Loading count options…" fields={["Location", "Category"]} />
          ) : null}
        </Stack>
      ) : active ? (
        <StocktakeSession
          key={active.id}
          stocktake={active}
          canMutate={canMutate && current}
          onLinePatched={handleLinePatched}
          onFinished={load}
          onPause={() => {
            sessionDismissedRef.current = true;
            setActive(null);
          }}
          onError={setError}
        />
      ) : (
        <Stack gap={6}>
          <div>
            <h1 className="cds--type-productive-heading-04">Stocktakes</h1>
            <p className="cds--type-body-01">
              Count on-hand stock for one location. Choose a category to count only those SKUs.
            </p>
          </div>

          {!canMutate ? (
            <InlineNotification
              kind="warning"
              title="Permission required"
              subtitle="Only owner and warehouse roles can start or complete a stocktake."
              hideCloseButton
              lowContrast
            />
          ) : inProgress.length > 0 ? (
            <Stack gap={4}>
              <InlineNotification
                kind="info"
                title="Stocktake paused"
                subtitle={`${inProgress[0].location_name}${inProgress[0].category ? ` (${inProgress[0].category})` : ""} is still in progress. Resume to continue counting.`}
                hideCloseButton
                lowContrast
              />
              <Button
                onClick={() => {
                  sessionDismissedRef.current = false;
                  void load();
                }}
              >
                Resume
              </Button>
            </Stack>
          ) : (
            <Stack gap={5}>
              <Select
                id="stocktake-location"
                labelText="Location"
                value={locationId}
                onChange={(event) => setLocationId(event.target.value)}
                helperText={
                  locations.length === 0 ? "No active locations available" : undefined
                }
              >
                <SelectItem value="" text="Select a location" />
                {locations.map((entry) => (
                  <SelectItem key={entry.id} value={entry.id} text={entry.name} />
                ))}
              </Select>
              <Select
                id="stocktake-category"
                labelText="Category"
                value={category}
                onChange={(event) => setCategory(event.target.value)}
                disabled={categoryTree.isPending}
                helperText={categoryTree.isError
                  ? "Categories could not be loaded. You can still count every SKU."
                  : "All categories counts every SKU. A category counts only its SKUs, sub-categories included."}
              >
                <SelectItem value="" text="All categories" />
                {categories.map((entry) => (
                  <SelectItem
                    key={entry.id}
                    value={entry.name}
                    text={`${entry.name} (${entry.sku_count} ${entry.sku_count === 1 ? "SKU" : "SKUs"})`}
                  />
                ))}
              </Select>
              <Button
                disabled={!current || submitting || !locationId}
                onClick={() => void handleStart()}
              >
                {submitting ? "Starting…" : "Start stocktake"}
              </Button>
            </Stack>
          )}
        </Stack>
      )}

      {!active || history.length > 0 ? (
        <HistoryTable
          context={history}
          rows={loading || loadError ? undefined : history}
          loading={loading}
          error={loadError}
          onRetry={() => void load()}
        />
      ) : null}
    </Stack>
  );
}
