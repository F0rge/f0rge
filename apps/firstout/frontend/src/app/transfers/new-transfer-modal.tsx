"use client";

import { currentForWrite } from "@/lib/query-client";
import { Button, ComboBox, InlineNotification, Modal, NumberInput, Select, SelectItem, Stack, TextArea } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";

import { BinSelect } from "@/components/bin-select";
import { useLocationBins } from "@/hooks/use-location-bins";
import { createTransfer, isActiveLocation, type SkuOption, type Transfer } from "@/lib/api";
import { formatQuantity, QUANTITY_STEP, quantityError } from "@/lib/quantity";
import { referenceQueries, stockQueries } from "@/lib/queries";
import {
  newTransferDraftLine,
  onHandAt,
  transferDraftValid,
  transferPayloadLines,
  type TransferDraftLine,
} from "@/lib/warehouse";

function skuItemToString(item: SkuOption | null): string {
  return item ? `${item.our_ref} — ${item.name}${item.is_archived ? " (Archived)" : ""}` : "";
}

function shouldFilterSku({ item, inputValue }: { item: SkuOption; inputValue: string | null }): boolean {
  return !inputValue || skuItemToString(item).toLowerCase().includes(inputValue.toLowerCase());
}

/**
 * Create a draft transfer. Saving moves no stock: dispatch takes it from the source, and
 * the destination's on-hand rises only when it receives the transfer.
 */
export function NewTransferModal({ open, onClose, onCreated, onError }: {
  open: boolean;
  onClose: () => void;
  onCreated: (transfer: Transfer) => void;
  onError: (message: string | null) => void;
}) {
  const [fromLocationId, setFromLocationId] = useState("");
  const [toLocationId, setToLocationId] = useState("");
  const [notes, setNotes] = useState("");
  const [lines, setLines] = useState<TransferDraftLine[]>(() => [newTransferDraftLine()]);
  const [submitting, setSubmitting] = useState(false);

  const locationsQuery = useQuery({ ...referenceQueries.locations, enabled: open });
  const skusQuery = useQuery({ ...referenceQueries.allSkus, enabled: open && Boolean(fromLocationId) });
  const inventoryQuery = useQuery({ ...stockQueries.inventory, enabled: open && Boolean(fromLocationId) });
  const locations = (locationsQuery.data ?? []).filter(isActiveLocation);
  const inventory = useMemo(
    () => new Map((inventoryQuery.data ?? []).map((entry) => [entry.sku_id, entry])),
    [inventoryQuery.data],
  );
  const onHand = (skuId: string) => onHandAt(inventory, skuId, fromLocationId);
  // Only what the source holds can leave it.
  const skuOptions = fromLocationId ? (skusQuery.data ?? []).filter((sku) => onHand(sku.id) > 0) : [];
  const { activeBins: fromBins, defaultBinId: fromDefaultBinId, current: fromBinsCurrent } = useLocationBins(fromLocationId);
  const { activeBins: toBins, defaultBinId: toDefaultBinId, current: toBinsCurrent } = useLocationBins(toLocationId);
  const loadError = locationsQuery.error ?? skusQuery.error ?? inventoryQuery.error;
  const valid = currentForWrite(inventoryQuery) &&
    lines.every((line) => (!line.fromBinId || fromBinsCurrent) && (!line.toBinId || toBinsCurrent)) &&
    transferDraftValid({ from: fromLocationId, to: toLocationId, lines }, onHand);

  function updateLine(key: string, patch: Partial<TransferDraftLine>) {
    setLines((current) => current.map((line) => (line.key === key ? { ...line, ...patch } : line)));
  }

  async function save() {
    if (!valid) return;
    setSubmitting(true);
    onError(null);
    try {
      const created = await createTransfer({
        from_location_id: fromLocationId,
        to_location_id: toLocationId,
        notes,
        lines: transferPayloadLines(lines, fromDefaultBinId, toDefaultBinId),
      });
      // Keep the route for the next draft; clear what was moved.
      setLines([newTransferDraftLine()]);
      setNotes("");
      onCreated(created);
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to create transfer.");
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Modal
      open={open}
      size="md"
      modalHeading="New transfer"
      modalLabel="Draft"
      primaryButtonText={submitting ? "Saving…" : "Save draft"}
      secondaryButtonText="Cancel"
      primaryButtonDisabled={submitting || !valid}
      onRequestClose={onClose}
      onRequestSubmit={() => void save()}
    >
      <Stack gap={5}>
        <p className="cds--type-body-01">
          Saving creates a transfer number only. Dispatch decreases source stock; the destination&apos;s
          on-hand rises only when it receives the transfer.
        </p>
        {loadError ? (
          <InlineNotification kind="error" title="Could not load locations or stock" subtitle={loadError.message} hideCloseButton lowContrast />
        ) : null}
        <Select
          id="transfer-from"
          labelText="From location"
          value={fromLocationId}
          onChange={(event) => {
            setFromLocationId(event.target.value);
            setLines((current) => current.map((line) => ({ ...line, skuId: "", fromBinId: "" })));
          }}
        >
          <SelectItem value="" text="Select source location" />
          {locations.filter((loc) => loc.id !== toLocationId).map((loc) => (
            <SelectItem key={loc.id} value={loc.id} text={loc.name} />
          ))}
        </Select>
        <Select
          id="transfer-to"
          labelText="To location"
          value={toLocationId}
          onChange={(event) => {
            setToLocationId(event.target.value);
            setLines((current) => current.map((line) => ({ ...line, toBinId: "" })));
          }}
        >
          <SelectItem value="" text="Select destination location" />
          {locations.filter((loc) => loc.id !== fromLocationId).map((loc) => (
            <SelectItem key={loc.id} value={loc.id} text={loc.name} />
          ))}
        </Select>
        <TextArea id="transfer-notes" labelText="Notes (optional)" rows={2} value={notes} onChange={(event) => setNotes(event.target.value)} />
        {lines.map((line, index) => {
          const available = line.skuId ? onHand(line.skuId) : 0;
          const qtyError = quantityError(line.qty);
          return (
            <Stack key={line.key} gap={4}>
              <h3 className="cds--type-productive-heading-01">Line {index + 1}</h3>
              <ComboBox
                id={`transfer-line-sku-${line.key}`}
                titleText="SKU"
                placeholder="Type to search..."
                items={skuOptions}
                itemToString={skuItemToString}
                shouldFilterItem={shouldFilterSku}
                selectedItem={skuOptions.find((sku) => sku.id === line.skuId) ?? null}
                onChange={({ selectedItem }) => updateLine(line.key, { skuId: selectedItem?.id ?? "" })}
                helperText={
                  !fromLocationId
                    ? "Choose a source location first"
                    : line.skuId
                      ? `${formatQuantity(available)} on hand at source`
                      : "Only SKUs with on-hand stock at the source are listed"
                }
                disabled={!fromLocationId}
              />
              <NumberInput
                id={`transfer-line-qty-${line.key}`}
                label="Quantity"
                helperText="Up to 4 decimal places."
                allowEmpty
                min={QUANTITY_STEP}
                step={QUANTITY_STEP}
                value={line.qty}
                onChange={(_event, { value }) => updateLine(line.key, { qty: value === "" ? "" : Number(value) })}
                invalid={Boolean(line.skuId) && (Boolean(qtyError) || (typeof line.qty === "number" && line.qty > available))}
                invalidText={qtyError ?? `Only ${formatQuantity(available)} available at source`}
                disabled={!line.skuId}
              />
              {fromLocationId ? (
                <BinSelect
                  id={`transfer-line-from-bin-${line.key}`}
                  labelText="From bin (optional)"
                  value={line.fromBinId}
                  bins={fromBins}
                  onChange={(fromBinId) => updateLine(line.key, { fromBinId })}
                  helperText="Leave as default to use the location default bin."
                />
              ) : null}
              {toLocationId ? (
                <BinSelect
                  id={`transfer-line-to-bin-${line.key}`}
                  labelText="To bin (optional)"
                  value={line.toBinId}
                  bins={toBins}
                  onChange={(toBinId) => updateLine(line.key, { toBinId })}
                  helperText="Leave as default to use the location default bin."
                />
              ) : null}
              {lines.length > 1 ? (
                <div>
                  <Button kind="ghost" size="sm" onClick={() => setLines((current) => current.filter((row) => row.key !== line.key))}>
                    Remove line
                  </Button>
                </div>
              ) : null}
            </Stack>
          );
        })}
        <div>
          <Button kind="ghost" size="sm" onClick={() => setLines((current) => [...current, newTransferDraftLine()])}>
            Add line
          </Button>
        </div>
      </Stack>
    </Modal>
  );
}
