"use client";

import { InlineNotification, Modal, Select, SelectItem, Stack, TextArea } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useRouter, useSearchParams } from "next/navigation";
import { useEffect, useMemo, useRef, useState } from "react";

import { ServerSearchComboBox } from "@/components/server-search-combo-box";
import { useAction } from "@/hooks/use-action";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import {
  createDelivery,
  getInvoice,
  getLayby,
  getSalesOrder,
  isActiveLocation,
  isInvoiceFullyPaid,
  listInvoices,
  listLaybys,
  listSalesOrders,
  type Delivery,
  type DeliverySourceType,
  type Invoice,
  type Layby,
  type Location,
  type SalesOrder,
} from "@/lib/api";
import { referenceQueries } from "@/lib/queries";

function defaultLocationId(locations: Location[]): string {
  const bedfordview = locations.find((entry) => entry.name.toLowerCase() === "bedfordview");
  return bedfordview?.id ?? locations[0]?.id ?? "";
}

/**
 * A new outbound delivery from a paid invoice, a layby or a sales order. Links from those
 * documents open it prefilled with `?invoice=`, `?layby=` or `?order=`.
 */
export function NewDeliveryModal({ open, onOpen, onClose, onCreated, onError }: {
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  onCreated: (delivery: Delivery) => void;
  onError: (message: string | null) => void;
}) {
  const router = useRouter();
  const searchParams = useSearchParams();
  const [saving, run] = useAction(onError);
  const [sourceType, setSourceType] = useState<DeliverySourceType>("invoice");
  const [invoiceId, setInvoiceId] = useState("");
  const [laybyId, setLaybyId] = useState("");
  const [salesOrderId, setSalesOrderId] = useState("");
  // null until staff pick one: the default dispatch location.
  const [locationChoice, setLocationId] = useState<string | null>(null);
  const [notes, setNotes] = useState("");
  const [sourceQuery, setSourceQuery] = useState("");
  const debouncedSourceQuery = useDebouncedValue(sourceQuery);
  const prefillConsumed = useRef(false);

  const locationsQuery = useQuery({ ...referenceQueries.locations, enabled: open });
  const locations = useMemo(() => (locationsQuery.data ?? []).filter(isActiveLocation), [locationsQuery.data]);
  const locationId = locationChoice ?? defaultLocationId(locations);

  const optionsQuery = useQuery({
    queryKey: ["deliveries", "source-options", sourceType, debouncedSourceQuery],
    queryFn: async () => {
      const q = debouncedSourceQuery || undefined;
      if (sourceType === "invoice") {
        const data = await listInvoices({ limit: 25, q });
        return data.items.filter(isInvoiceFullyPaid).map((invoice) => ({
          id: invoice.id,
          label: `${invoice.invoice_number} — ${invoice.customer_name}`,
        }));
      }
      if (sourceType === "sales_order") {
        const data = await listSalesOrders({ limit: 25, q });
        return data.items
          .filter((entry) => entry.status !== "cancelled")
          .map((order) => ({ id: order.id, label: `${order.so_number} — ${order.customer_name}` }));
      }
      const data = await listLaybys({ limit: 25, q });
      return data.items
        .filter((entry) => entry.status !== "cancelled")
        .map((layby) => ({ id: layby.id, label: `${layby.layby_number} — ${layby.customer_name}` }));
    },
    enabled: open,
    // Keep the options (and the selection) while the next search runs, but never across source types.
    placeholderData: (previous, previousQuery) => (previousQuery?.queryKey[2] === sourceType ? previous : undefined),
  });
  const sourceOptions = optionsQuery.data ?? [];

  const sourceId = sourceType === "invoice" ? invoiceId : sourceType === "sales_order" ? salesOrderId : laybyId;
  const previewQuery = useQuery<Invoice | Layby | SalesOrder>({
    queryKey: ["deliveries", "source-preview", sourceType, sourceId],
    queryFn: () =>
      sourceType === "invoice" ? getInvoice(sourceId)
        : sourceType === "sales_order" ? getSalesOrder(sourceId)
          : getLayby(sourceId),
    enabled: Boolean(sourceId),
  });
  const sourcePreview = sourceId ? previewQuery.data ?? null : null;
  const sourceLoading = Boolean(sourceId) && previewQuery.isFetching;
  const loadFailure = locationsQuery.error ?? optionsQuery.error ?? previewQuery.error;

  useEffect(() => {
    if (prefillConsumed.current) return;
    const invoicePrefill = searchParams.get("invoice");
    const laybyPrefill = searchParams.get("layby");
    const orderPrefill = searchParams.get("order");
    if (!invoicePrefill && !laybyPrefill && !orderPrefill) return;
    prefillConsumed.current = true;
    if (invoicePrefill) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- takes the prefill from the URL once
      setSourceType("invoice");
      setInvoiceId(invoicePrefill);
    } else if (laybyPrefill) {
      setSourceType("layby");
      setLaybyId(laybyPrefill);
    } else if (orderPrefill) {
      setSourceType("sales_order");
      setSalesOrderId(orderPrefill);
    }
    onOpen();
    const next = new URLSearchParams(searchParams.toString());
    next.delete("invoice");
    next.delete("layby");
    next.delete("order");
    const qs = next.toString();
    router.replace(qs ? `/deliveries?${qs}` : "/deliveries");
  }, [searchParams, router, onOpen]);

  const formValid = Boolean(
    locationId &&
      ((sourceType === "invoice" && invoiceId) ||
        (sourceType === "layby" && laybyId) ||
        (sourceType === "sales_order" && salesOrderId)),
  );

  async function handleCreate() {
    if (!formValid) return;
    await run(async () => {
      const created = await createDelivery({
        source_type: sourceType,
        invoice_id: sourceType === "invoice" ? invoiceId : undefined,
        layby_id: sourceType === "layby" ? laybyId : undefined,
        sales_order_id: sourceType === "sales_order" ? salesOrderId : undefined,
        location_id: locationId,
        notes: notes.trim() || undefined,
      });
      onCreated(created);
    }, "Failed to create delivery.");
  }

  const search = (key: string, titleText: string, placeholder: string, selectedId: string, select: (id: string) => void) => (
    <ServerSearchComboBox
      key={key}
      id={key}
      titleText={titleText}
      placeholder={placeholder}
      items={sourceOptions}
      selectedId={selectedId}
      onSearch={setSourceQuery}
      onSelect={(option) => select(option?.id ?? "")}
    />
  );

  return (
    <Modal
      open={open}
      modalHeading="New delivery"
      primaryButtonText={saving ? "Creating…" : "Create delivery"}
      secondaryButtonText="Cancel"
      primaryButtonDisabled={saving || !formValid || sourceLoading}
      onRequestClose={onClose}
      onRequestSubmit={() => void handleCreate()}
    >
      <Stack gap={5}>
        {loadFailure ? (
          <InlineNotification kind="error" title="Could not load delivery sources" subtitle={loadFailure.message} hideCloseButton lowContrast />
        ) : null}
        <Select
          id="delivery-source-type"
          labelText="Source type"
          value={sourceType}
          onChange={(event) => {
            setSourceType(event.target.value as DeliverySourceType);
            setInvoiceId("");
            setLaybyId("");
            setSalesOrderId("");
            setSourceQuery("");
          }}
        >
          <SelectItem value="invoice" text="Invoice" />
          <SelectItem value="layby" text="Layby" />
          <SelectItem value="sales_order" text="Sales order" />
        </Select>
        {sourceType === "invoice"
          ? search("delivery-invoice", "Invoice", "Search paid invoices…", invoiceId, setInvoiceId)
          : sourceType === "sales_order"
            ? search("delivery-sales-order", "Sales order", "Search sales orders…", salesOrderId, setSalesOrderId)
            : search("delivery-layby", "Layby", "Search laybys…", laybyId, setLaybyId)}
        <Select
          id="delivery-location"
          labelText="Dispatch location"
          value={locationId}
          onChange={(event) => setLocationId(event.target.value)}
          helperText={locations.length === 0 ? "No active locations available" : undefined}
        >
          <SelectItem value="" text="Select a location" />
          {locations.map((entry) => (
            <SelectItem key={entry.id} value={entry.id} text={entry.name} />
          ))}
        </Select>
        {sourceLoading ? (
          <p className="cds--type-body-01">Loading line preview…</p>
        ) : sourcePreview ? (
          <Stack gap={3}>
            <p className="cds--type-label-01">Line preview</p>
            <ul className="cds--type-body-01" style={{ margin: 0, paddingLeft: "1.25rem" }}>
              {"lines" in sourcePreview
                ? sourcePreview.lines.map((line) => (
                    <li key={line.id}>
                      {"our_ref" in line ? `${line.our_ref} — ${line.name} × ${line.qty}` : `${line.description} × ${line.qty}`}
                    </li>
                  ))
                : null}
            </ul>
          </Stack>
        ) : null}
        <TextArea id="delivery-notes" labelText="Notes (optional)" value={notes} onChange={(event) => setNotes(event.target.value)} rows={3} />
      </Stack>
    </Modal>
  );
}
