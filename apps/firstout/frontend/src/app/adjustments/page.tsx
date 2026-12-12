"use client";

import { formatDateTime } from "@/lib/dates";
import { isAccessDenied } from "@/lib/query-client";
import { PageLoading } from "@/components/page-loading";
import { Button, InlineNotification, Select, SelectItem, Stack, TextInput } from "@carbon/react";
import { useQueryClient } from "@tanstack/react-query";
import { useSearchParams } from "next/navigation";
import { Suspense, useCallback, useEffect, useRef, useState } from "react";

import {
  ADJUSTMENT_REASON_LABELS,
  ADJUSTMENT_REASONS,
  ADJUSTMENT_STATUS_LABELS,
  ApiError,
  canReceive,
  createAdjustment,
  getAdjustment,
  getSku,
  isActiveLocation,
  listAdjustments,
  listInventoryLevels,
  type Adjustment,
  type AdjustmentLine,
  type AdjustmentReason,
  type AdjustmentSummary,
  type InventoryLevel,
  type Location,
  type SkuOption,
} from "@/lib/api";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { rowOptions } from "@/lib/record-workspace";
import { PREFILL_SKU_PARAM } from "@/lib/sku-panel";

import { AdjustmentDraft } from "./adjustment-draft";
import { AdjustmentView } from "./adjustment-view";

function withLines(entry: Adjustment | AdjustmentSummary): Adjustment {
  return { ...entry, lines: entry.lines ?? [] };
}

function locationLabel(entry: AdjustmentSummary, locations: Location[]): string {
  return entry.location_name ?? locations.find((loc) => loc.id === entry.location_id)?.name ?? "—";
}

/** Completed and cancelled adjustments. Context: the same rows, for the location options. */
const HistoryTable = createWorkspaceTable<AdjustmentSummary, readonly AdjustmentSummary[]>({
  id: "adjustment-history",
  title: "History",
  plural: "adjustments",
  singular: "adjustment",
  source: { kind: "rows" },
  defaultSort: "-created_at",
  getRowId: (entry) => entry.id,
  getRowLabel: (entry) => `${entry.location_name} ${formatDateTime(entry.created_at)}`,
  searchPlaceholder: "Search by location or notes",
  empty: { title: "No adjustments", description: "No completed or cancelled adjustments yet." },
  fields: (rows): WorkspaceField[] => [
    {
      key: "location_name", label: "Location", type: "enum", quick: true, allLabel: "All locations",
      options: rowOptions(rows, (entry) => entry.location_name),
    },
    {
      key: "reason", label: "Reason", type: "enum", quick: true, allLabel: "All reasons",
      options: ADJUSTMENT_REASONS.map((value) => ({ value, label: ADJUSTMENT_REASON_LABELS[value] })),
    },
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: (["completed", "cancelled"] as const).map((value) => ({ value, label: ADJUSTMENT_STATUS_LABELS[value] })),
    },
    { key: "notes", label: "Notes", type: "text", nullable: true },
    { key: "created_at", label: "Date", type: "date" },
  ],
  columns: [
    // The row's open button (onRowOpen) for completed adjustments: plain content only.
    { key: "location_name", label: "Location", sortable: true, render: (entry) => entry.location_name },
    { key: "reason", label: "Reason", sortable: true, render: (entry) => ADJUSTMENT_REASON_LABELS[entry.reason] },
    { key: "status", label: "Status", sortable: true, render: (entry) => ADJUSTMENT_STATUS_LABELS[entry.status] },
    { key: "created_at", label: "Date", sortable: true, render: (entry) => formatDateTime(entry.created_at) },
  ],
});

export default function AdjustmentsPage() {
  return (
    <Suspense fallback={<PageLoading kind="status" label="Loading adjustments…" />}>
      <AdjustmentsContent />
    </Suspense>
  );
}

function AdjustmentsContent() {
  const { user, refreshUser } = useAuth();
  const signedIn = Boolean(user);
  // `/adjustments?prefill_sku=<id>` (Adjust stock on a SKU): that SKU is ready on the draft's first line.
  const prefillSkuId = useSearchParams().get(PREFILL_SKU_PARAM);
  const canMutate = canReceive(user);
  const client = useQueryClient();
  const [summaries, setSummaries] = useState<AdjustmentSummary[]>([]);
  const [locations, setLocations] = useState<Location[]>([]);
  const [prefillSku, setPrefillSku] = useState<{ our_ref: string; name: string } | null>(null);
  const [skus, setSkus] = useState<SkuOption[]>([]);
  const [inventory, setInventory] = useState<InventoryLevel[]>([]);
  const [active, setActive] = useState<Adjustment | null>(null);
  const [viewing, setViewing] = useState<Adjustment | null>(null);
  const [locationId, setLocationId] = useState("");
  const [reason, setReason] = useState<AdjustmentReason | "">("");
  const [notes, setNotes] = useState("");
  const [loading, setLoading] = useState(true);
  const [current, setCurrent] = useState(false);
  const loadSequence = useRef(0);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const clearDeniedData = useCallback(() => {
    setCurrent(false);
    setSummaries([]);
    setLocations([]);
    setPrefillSku(null);
    setSkus([]);
    setInventory([]);
    setActive(null);
    setViewing(null);
    void refreshUser();
  }, [refreshUser]);

  const load = useCallback(async () => {
    const sequence = ++loadSequence.current;
    setCurrent(false);
    setError(null);
    try {
      const [summaryData, locationData] = await Promise.all([
        listAdjustments(),
        client.fetchQuery(referenceQueries.locations),
      ]);
      const draft = summaryData.find((entry) => entry.status === "draft");
      if (draft) {
        const [detail, skuData, levels] = await Promise.all([
          getAdjustment(draft.id), client.fetchQuery(referenceQueries.allSkus), listInventoryLevels(),
        ]);
        if (sequence !== loadSequence.current) return;
        setSkus(skuData);
        setInventory(levels);
        setActive(withLines(detail));
        setViewing(null);
        setPrefillSku(null);
      } else {
        const prefill = prefillSkuId && canMutate ? await getSku(prefillSkuId).catch((err) => {
          if (err instanceof ApiError && err.status === 404) return null;
          throw err;
        }) : null;
        if (sequence !== loadSequence.current) return;
        setActive(null);
        setPrefillSku(prefill);
      }
      setSummaries(summaryData);
      setLocations(locationData.filter(isActiveLocation));
      setCurrent(true);
    } catch (err) {
      if (sequence !== loadSequence.current) return;
      if (isAccessDenied(err)) clearDeniedData();
      setError(err instanceof Error ? err.message : "Failed to load adjustments.");
    } finally {
      if (sequence === loadSequence.current) setLoading(false);
    }
  }, [client, clearDeniedData, prefillSkuId, canMutate]);

  useEffect(() => {
    if (signedIn) {
      void load();
    }
  }, [signedIn, load]);

  const history = summaries.filter((entry) => entry.status !== "draft");
  // The last load failed (not a failed draft start): the history table shows the error.
  const loadError = !loading && !current && error ? new Error(error) : null;

  async function handleStart() {
    if (!current || !canMutate || !locationId || !reason) {
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      const trimmedNotes = notes.trim();
      await createAdjustment({
        location_id: locationId,
        reason,
        ...(trimmedNotes ? { notes: trimmedNotes } : {}),
      });
      setLocationId("");
      setReason("");
      setNotes("");
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        setError(err.message);
        await load();
      } else {
        setError(err instanceof Error ? err.message : "Failed to start draft.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  function handleLinesChanged(lines: AdjustmentLine[]) {
    setActive((current) => (current ? { ...current, lines } : current));
  }

  async function handleOpenCompleted(entry: AdjustmentSummary) {
    if (!current || entry.status !== "completed" || active) {
      return;
    }
    const sequence = ++loadSequence.current;
    setError(null);
    try {
      const [detail, levels] = await Promise.all([getAdjustment(entry.id), listInventoryLevels()]);
      if (sequence !== loadSequence.current) return;
      setInventory(levels);
      setViewing(withLines(detail));
    } catch (err) {
      if (sequence !== loadSequence.current) return;
      if (isAccessDenied(err)) clearDeniedData();
      setError(err instanceof Error ? err.message : "Failed to load adjustment.");
    }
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

      <InlineNotification
        kind="info"
        title="GL impact"
        subtitle="Increases debit Inventory 1300 / credit Opening balances 3000; decreases debit COGS 5000 / credit Inventory 1300."
        hideCloseButton
        lowContrast
      />

      {loading ? (
        <Stack gap={6}>
          <div>
            <h1 className="cds--type-productive-heading-04">Stock Adjustment</h1>
            <p className="cds--type-body-01">
              Create an adjustment to correct on-hand inventory levels or write off damaged stock.
            </p>
          </div>
          {canMutate ? (
            <PageLoading kind="form" label="Loading adjustment options…" fields={["Location", "Reason", "Notes"]} />
          ) : null}
        </Stack>
      ) : active ? (
        <AdjustmentDraft
          key={active.id}
          adjustment={active}
          locationName={locationLabel(active, locations)}
          skus={skus}
          inventory={inventory}
          canMutate={canMutate && current}
          onLinesChanged={handleLinesChanged}
          onFinished={load}
          onError={setError}
          initialSkuId={prefillSkuId}
        />
      ) : viewing ? (
        <AdjustmentView
          adjustment={viewing}
          locationName={locationLabel(viewing, locations)}
          inventory={inventory}
          onBack={() => setViewing(null)}
        />
      ) : (
        <Stack gap={6}>
          <div>
            <h1 className="cds--type-productive-heading-04">Stock Adjustment</h1>
            <p className="cds--type-body-01">
              Create an adjustment to correct on-hand inventory levels or write off damaged stock.
            </p>
          </div>

          {prefillSku && canMutate ? (
            <InlineNotification
              kind="info"
              title={`Adjusting ${prefillSku.our_ref} · ${prefillSku.name}`}
              subtitle="Choose the location and reason, then start the draft. The SKU is ready on its first line."
              hideCloseButton
              lowContrast
            />
          ) : null}
          {!canMutate ? (
            <InlineNotification
              kind="warning"
              title="Permission required"
              subtitle="Only owner and warehouse roles can start or complete an adjustment."
              hideCloseButton
              lowContrast
            />
          ) : (
            <Stack gap={5}>
              <Select
                id="adjustment-location"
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
                id="adjustment-reason"
                labelText="Reason"
                value={reason}
                onChange={(event) => setReason(event.target.value as AdjustmentReason | "")}
              >
                <SelectItem value="" text="Select a reason" />
                {ADJUSTMENT_REASONS.map((entry) => (
                  <SelectItem key={entry} value={entry} text={ADJUSTMENT_REASON_LABELS[entry]} />
                ))}
              </Select>
              <TextInput
                id="adjustment-notes"
                labelText="Notes"
                placeholder="e.g., Found during Q3 audit, pallet damage..."
                value={notes}
                onChange={(event) => setNotes(event.target.value)}
              />
              <Button
                disabled={!current || submitting || !locationId || !reason}
                onClick={() => void handleStart()}
              >
                {submitting ? "Starting…" : "Start draft"}
              </Button>
            </Stack>
          )}
        </Stack>
      )}

      {!(active || viewing) || history.length > 0 ? (
        <HistoryTable
          context={history}
          rows={loading || loadError ? undefined : history}
          loading={loading}
          error={loadError}
          onRetry={() => void load()}
          // A completed adjustment opens read-only; none opens while a draft is in progress.
          canOpenRow={(entry) => current && entry.status === "completed" && !active}
          onRowOpen={(entry) => void handleOpenCompleted(entry)}
        />
      ) : null}
    </Stack>
  );
}
