"use client";

import { Checkbox, Select, SelectItem, Stack } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { confirmSalesOrder, isActiveLocation, type SalesOrder } from "@/lib/api";
import { referenceQueries } from "@/lib/queries";

import { ActionModal } from "@/components/action-modal";

export { ActionModal } from "@/components/action-modal";

export type StockChoice = { holdStock: boolean; locationId: string };

/**
 * Hold now, or leave stock on the shelf until the invoice. Either way the order needs a
 * location: the invoice issues unheld lines from it, and an open order's location cannot
 * be changed afterwards.
 */
export function StockLocationFields({ idPrefix, value, onChange }: {
  idPrefix: string;
  value: StockChoice;
  onChange: (value: StockChoice) => void;
}) {
  const locations = useQuery(referenceQueries.locations);
  const active = (locations.data ?? []).filter(isActiveLocation);
  return (
    <Stack gap={5}>
      <Checkbox
        id={`${idPrefix}-hold`}
        labelText="Hold stock now"
        helperText="Takes the stock off the shelf for this order. Lines without enough stock wait for it."
        checked={value.holdStock}
        onChange={(_, { checked }) => onChange({ ...value, holdStock: checked })}
      />
      <Select
        id={`${idPrefix}-location`}
        labelText={value.holdStock ? "Hold at" : "Issue stock from"}
        helperText={value.holdStock
          ? "Required. The invoice takes stock from here, and it can't be changed later."
          : "Required. Stock leaves this location when the order is invoiced, and it can't be changed later."}
        value={value.locationId}
        invalid={locations.isError}
        invalidText="Could not load locations."
        onChange={(event) => onChange({ ...value, locationId: event.target.value })}
      >
        <SelectItem value="" text={locations.isPending ? "Loading…" : "Choose a location"} />
        {active.map((location) => (
          <SelectItem key={location.id} value={location.id} text={`${location.name} (${location.type})`} />
        ))}
      </Select>
    </Stack>
  );
}

/** Draft orders (the trade portal's) become open, optionally holding stock. */
export function ConfirmOrderModal({ order, onClose, onConfirmed }: {
  order: { id: string; so_number: string } | null;
  onClose: () => void;
  onConfirmed: (order: SalesOrder) => void | Promise<void>;
}) {
  const [stock, setStock] = useState<StockChoice>({ holdStock: true, locationId: "" });
  return (
    <ActionModal
      open={Boolean(order)}
      heading={`Confirm ${order?.so_number ?? "sales order"}`}
      primaryText="Confirm order"
      primaryDisabled={!stock.locationId}
      onClose={onClose}
      onSubmit={async () => {
        if (!order) return;
        const confirmed = await confirmSalesOrder(order.id, {
          hold_stock: stock.holdStock,
          location_id: stock.locationId,
        });
        await onConfirmed(confirmed);
      }}
    >
      <StockLocationFields idPrefix="confirm-order" value={stock} onChange={setStock} />
    </ActionModal>
  );
}
