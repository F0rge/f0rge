"use client";

import { Checkbox, InlineNotification, Modal, Select, SelectItem, Stack } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";

import { confirmSalesOrder, isActiveLocation, type SalesOrder } from "@/lib/api";
import { referenceQueries } from "@/lib/queries";

/**
 * A confirm dialog whose failure shows inside the dialog, not behind it.
 * ponytail: local on purpose; swap for the shared dialog-error seam once it lands.
 */
export function ActionModal({
  open, heading, primaryText, secondaryText = "Cancel", danger, primaryDisabled, onClose, onSubmit, children,
}: {
  open: boolean;
  heading: string;
  primaryText: string;
  secondaryText?: string;
  danger?: boolean;
  primaryDisabled?: boolean;
  onClose: () => void;
  /** Throw to keep the dialog open with the message; close it yourself on success. */
  onSubmit: () => Promise<void>;
  children?: ReactNode;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit() {
    setBusy(true);
    setError(null);
    try {
      await onSubmit();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Something went wrong.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      open={open}
      danger={danger}
      modalHeading={heading}
      primaryButtonText={busy ? "Working…" : primaryText}
      secondaryButtonText={secondaryText}
      primaryButtonDisabled={busy || primaryDisabled}
      onRequestClose={() => {
        if (busy) return;
        setError(null);
        onClose();
      }}
      onRequestSubmit={() => void submit()}
    >
      <Stack gap={5}>
        {error && (
          <InlineNotification kind="error" title="Not done" subtitle={error} hideCloseButton lowContrast role="alert" />
        )}
        {children}
      </Stack>
    </Modal>
  );
}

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
