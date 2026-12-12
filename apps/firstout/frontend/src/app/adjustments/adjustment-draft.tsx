"use client";

import { formatDateTime } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { Button, ComboBox, NumberInput, Stack } from "@carbon/react";
import { Checkmark } from "@carbon/icons-react";
import { useMemo, useRef, useState } from "react";

import {
  ADJUSTMENT_REASON_LABELS,
  addAdjustmentLine,
  cancelAdjustment,
  completeAdjustment,
  deleteAdjustmentLine,
  formatPriceAmount,
  patchAdjustmentLine,
  type Adjustment,
  type AdjustmentLine,
  type InventoryLevel,
  type SkuOption,
} from "@/lib/api";
import { isQuantity, QUANTITY_STEP, quantityError } from "@/lib/quantity";

import {
  AdjustmentLinesTable,
  draftFromLine,
  lineEffectiveCost,
  type LineDraft,
  type LineDraftValue,
} from "./adjustment-lines-table";

type AdjustmentDraftProps = {
  adjustment: Adjustment;
  locationName: string;
  skus: SkuOption[];
  inventory: InventoryLevel[];
  canMutate: boolean;
  onLinesChanged: (lines: AdjustmentLine[]) => void;
  onFinished: () => Promise<void>;
  onError: (message: string) => void;
  /** Preselects this SKU in the add-line picker (`/adjustments?prefill_sku=<id>`). */
  initialSkuId?: string | null;
};

export function skuItemToString(item: SkuOption | null): string {
  if (!item) {
    return "";
  }
  return `${item.our_ref} — ${item.name}${item.is_archived ? " (Archived)" : ""}`;
}

function shouldFilterSku({
  item,
  itemToString,
  inputValue,
}: {
  item: SkuOption;
  itemToString?: (item: SkuOption | null) => string;
  inputValue: string | null;
}): boolean {
  if (!inputValue) {
    return true;
  }
  const haystack = (itemToString ?? skuItemToString)(item).toLowerCase();
  return haystack.includes(inputValue.toLowerCase());
}

function draftsFromLines(
  lines: AdjustmentLine[],
  inventory: InventoryLevel[],
  locationId: string,
): Record<string, LineDraft> {
  const next: Record<string, LineDraft> = {};
  for (const line of lines) {
    next[line.id] = draftFromLine(line, inventory, locationId);
  }
  return next;
}

function isCostDirty(
  line: AdjustmentLine,
  draft: LineDraft,
  inventory: InventoryLevel[],
  locationId: string,
): boolean {
  if (typeof draft.unit_cost !== "number" || draft.unit_cost <= 0) {
    return false;
  }
  const baseline = lineEffectiveCost(line, inventory, locationId);
  if (baseline === null) {
    return true;
  }
  return formatPriceAmount(draft.unit_cost) !== formatPriceAmount(baseline);
}

function isQtyDirty(line: AdjustmentLine, draft: LineDraft): boolean {
  return (
    typeof draft.qty_delta === "number" &&
    draft.qty_delta !== 0 &&
    draft.qty_delta !== line.qty_delta
  );
}

export function AdjustmentDraft({
  adjustment,
  locationName,
  skus,
  inventory,
  canMutate,
  onLinesChanged,
  onFinished,
  onError,
  initialSkuId,
}: AdjustmentDraftProps) {
  // Only a SKU the picker offers (not archived away, not already on a line).
  const [skuId, setSkuId] = useState(() =>
    initialSkuId && skus.some((sku) => sku.id === initialSkuId) && !adjustment.lines.some((line) => line.sku_id === initialSkuId)
      ? initialSkuId : "");
  const [qtyDelta, setQtyDelta] = useState<number | "">("");
  const [unitCost, setUnitCost] = useState<number | "">("");
  const [adding, setAdding] = useState(false);
  const { confirm, confirmation } = useActionConfirmation();
  const [busy, setBusy] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, LineDraft>>(() =>
    draftsFromLines(adjustment.lines, inventory, adjustment.location_id),
  );
  const draftsRef = useRef(drafts);

  const addedSkuIds = useMemo(
    () => new Set(adjustment.lines.map((line) => line.sku_id)),
    [adjustment.lines],
  );
  const skuOptions = useMemo(
    () => skus.filter((sku) => !addedSkuIds.has(sku.id)),
    [addedSkuIds, skus],
  );
  const selectedSku = skuOptions.find((sku) => sku.id === skuId) ?? null;
  const numericDelta = typeof qtyDelta === "number" ? qtyDelta : 0;
  const canAdd = canMutate && Boolean(skuId) && isQuantity(qtyDelta, "delta");

  function setDraftField(lineId: string, field: keyof LineDraft, value: LineDraftValue) {
    setDrafts((current) => {
      const line = adjustment.lines.find((entry) => entry.id === lineId);
      const prev =
        current[lineId] ??
        (line
          ? draftFromLine(line, inventory, adjustment.location_id)
          : { qty_delta: "" as const, unit_cost: "" as const });
      const next = { ...current, [lineId]: { ...prev, [field]: value } };
      draftsRef.current = next;
      return next;
    });
  }

  function seedDraft(line: AdjustmentLine) {
    setDrafts((current) => {
      const next = {
        ...current,
        [line.id]: draftFromLine(line, inventory, adjustment.location_id),
      };
      draftsRef.current = next;
      return next;
    });
  }

  function dropDraft(lineId: string) {
    setDrafts((current) => {
      const next = { ...current };
      delete next[lineId];
      draftsRef.current = next;
      return next;
    });
  }

  async function patchLine(line: AdjustmentLine): Promise<AdjustmentLine | null> {
    const draft = draftsRef.current[line.id];
    if (!canMutate || !draft) {
      return null;
    }
    const error = quantityError(draft.qty_delta, "delta");
    if (error) {
      throw new Error(`${line.our_ref}: ${error}`);
    }
    const payload: { qty_delta?: number; unit_cost_zar?: string } = {};
    if (isQtyDirty(line, draft)) {
      payload.qty_delta = draft.qty_delta as number;
    }
    if (isCostDirty(line, draft, inventory, adjustment.location_id)) {
      payload.unit_cost_zar = formatPriceAmount(draft.unit_cost as number);
    }
    if (payload.qty_delta === undefined && payload.unit_cost_zar === undefined) {
      return null;
    }
    const updated = await patchAdjustmentLine(adjustment.id, line.id, payload);
    seedDraft(updated);
    return updated;
  }

  async function saveLine(lineId: string): Promise<void> {
    const line = adjustment.lines.find((entry) => entry.id === lineId);
    if (!line) {
      return;
    }
    const updated = await patchLine(line);
    if (updated) {
      onLinesChanged(adjustment.lines.map((entry) => (entry.id === updated.id ? updated : entry)));
    }
  }

  async function flushDrafts() {
    for (const line of adjustment.lines) {
      const draft = draftsRef.current[line.id];
      const error = draft ? quantityError(draft.qty_delta, "delta") : null;
      if (error) {
        throw new Error(`${line.our_ref}: ${error}`);
      }
    }
    let next = [...adjustment.lines];
    for (const line of adjustment.lines) {
      const current = next.find((entry) => entry.id === line.id) ?? line;
      const draft = draftsRef.current[current.id];
      if (!draft || !(isQtyDirty(current, draft) || isCostDirty(current, draft, inventory, adjustment.location_id))) {
        continue;
      }
      const updated = await patchLine(current);
      if (updated) {
        next = next.map((entry) => (entry.id === updated.id ? updated : entry));
      }
    }
    onLinesChanged(next);
  }

  async function handleAddLine() {
    if (!canAdd) {
      return;
    }
    setAdding(true);
    try {
      const cost =
        typeof unitCost === "number" && Number.isFinite(unitCost)
          ? formatPriceAmount(unitCost)
          : undefined;
      const line = await addAdjustmentLine(adjustment.id, {
        sku_id: skuId,
        qty_delta: numericDelta,
        ...(cost ? { unit_cost_zar: cost } : {}),
      });
      onLinesChanged([...adjustment.lines, line]);
      seedDraft(line);
      setSkuId("");
      setQtyDelta("");
      setUnitCost("");
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to add line.");
    } finally {
      setAdding(false);
    }
  }

  async function handleRemove(lineId: string) {
    if (!canMutate) {
      return;
    }
    setBusy(true);
    try {
      await deleteAdjustmentLine(adjustment.id, lineId);
      dropDraft(lineId);
      onLinesChanged(adjustment.lines.filter((line) => line.id !== lineId));
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to remove line.");
    } finally {
      setBusy(false);
    }
  }

  async function handleLineBlur(lineId: string) {
    try {
      await saveLine(lineId);
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to update line.");
    }
  }

  async function handleComplete() {
    if (!canMutate) {
      return;
    }
    setBusy(true);
    try {
      await flushDrafts();
      await completeAdjustment(adjustment.id);
      await onFinished();
    } finally {
      setBusy(false);
    }
  }

  async function handleCancel() {
    if (!canMutate) {
      return;
    }
    setBusy(true);
    try {
      await cancelAdjustment(adjustment.id);
      await onFinished();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Stack gap={6}>
      {confirmation}
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Stock Adjustment</h1>
          <p className="cds--type-body-01">
            {locationName} • {ADJUSTMENT_REASON_LABELS[adjustment.reason]} • Draft
            {` • Started ${formatDateTime(adjustment.created_at)}`}
          </p>
        </div>
        {canMutate ? (
          <div style={{ display: "flex", gap: "0.75rem" }}>
            <Button kind="danger" disabled={busy || adding} onClick={(event) => confirm(event.currentTarget, {
              heading: "Cancel adjustment?",
              description: `Close this draft adjustment for ${locationName} without changing inventory.`,
              primaryText: "Cancel adjustment",
              danger: true,
              secondaryText: "Keep adjustment",
              onSubmit: handleCancel,
            })}>
              Cancel
            </Button>
            <Button
              disabled={busy || adding || adjustment.lines.length === 0}
              renderIcon={Checkmark}
              onClick={(event) => confirm(event.currentTarget, {
                heading: "Complete adjustment?",
                description: `Post the quantity and cost adjustments to inventory at ${locationName}.`,
                primaryText: "Complete adjustment",
                onSubmit: handleComplete,
              })}
            >
              Complete Adjustment
            </Button>
          </div>
        ) : null}
      </div>

      {canMutate ? (
        <Stack gap={5}>
          <ComboBox
            id="adjustment-sku"
            titleText="SKU"
            placeholder="Type to search..."
            items={skuOptions}
            itemToString={skuItemToString}
            shouldFilterItem={shouldFilterSku}
            selectedItem={selectedSku}
            onChange={({ selectedItem }) => setSkuId(selectedItem?.id ?? "")}
            helperText={
              skuOptions.length === 0 ? "All catalogue SKUs are already on this draft" : undefined
            }
            disabled={busy || adding}
          />
          <NumberInput
            id="adjustment-qty-delta"
            label="Quantity delta"
            helperText="Positive increases on-hand; negative decreases. Up to 4 decimal places."
            allowEmpty
            step={QUANTITY_STEP}
            invalid={qtyDelta !== "" && Boolean(quantityError(qtyDelta, "delta"))}
            invalidText={quantityError(qtyDelta, "delta") ?? undefined}
            value={qtyDelta}
            onChange={(_event, { value }) => {
              setQtyDelta(value === "" ? "" : Number(value));
            }}
          />
          <NumberInput
            id="adjustment-unit-cost"
            label="Unit cost (ZAR)"
            helperText="Optional. Omit to keep the existing location cost."
            allowEmpty
            min={0}
            step={0.01}
            value={unitCost}
            onChange={(_event, { value }) => {
              setUnitCost(value === "" ? "" : Number(value));
            }}
          />
          <Button disabled={!canAdd || adding || busy} onClick={() => void handleAddLine()}>
            {adding ? "Adding…" : "Add Line"}
          </Button>
        </Stack>
      ) : null}

      <AdjustmentLinesTable
        lines={adjustment.lines}
        locationId={adjustment.location_id}
        inventory={inventory}
        canMutate={canMutate}
        busy={busy || adding}
        drafts={canMutate ? drafts : undefined}
        onDraftChange={canMutate ? setDraftField : undefined}
        onLineBlur={canMutate ? (lineId) => void handleLineBlur(lineId) : undefined}
        onRemove={canMutate ? handleRemove : undefined}
      />
    </Stack>
  );
}
