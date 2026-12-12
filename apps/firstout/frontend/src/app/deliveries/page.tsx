"use client";

import { formatDate, formatDateTime } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { Button, InlineNotification, SkeletonText, Stack, Tag } from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import Link from "next/link";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { Suspense, useCallback, useState } from "react";

import { ErrorNotice } from "@/components/error-notice";
import {
  RecordDetail,
  RecordDetails,
  RecordWorkspace,
  type RecordWorkspaceAdapter,
} from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import {
  DELIVERY_STATUS_LABELS,
  cancelDelivery,
  canMutateDeliveries,
  completeDelivery,
  conflictCode,
  getDelivery,
  loadDelivery,
  packDelivery,
  type DeliveryStatus,
  type WorkspaceDeliveryRow,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import {
  DELIVERY_SOURCE_LABELS,
  DELIVERY_STATUS_TAGS,
  deliveryActions,
  deliverySource,
  recordSearch,
} from "@/lib/warehouse";
import { NewDeliveryModal } from "./new-delivery-modal";

const DEFAULT_SORT = "-created_at";

function StatusTag({ status }: { status: DeliveryStatus }) {
  return <Tag size="sm" type={DELIVERY_STATUS_TAGS[status]}>{DELIVERY_STATUS_LABELS[status]}</Tag>;
}

function SourceLink({ row }: { row: WorkspaceDeliveryRow }) {
  const href = row.invoice_id ? `/invoices/${row.invoice_id}` : row.sales_order_id ? `/orders/${row.sales_order_id}` : null;
  return href ? <Link className="cds--link" href={href}>{deliverySource(row)}</Link> : <>{deliverySource(row)}</>;
}

function DeliveryLines({ id }: { id: string }) {
  const delivery = useQuery({ queryKey: ["deliveries", id], queryFn: () => getDelivery(id) });
  if (delivery.isPending) return <SkeletonText paragraph lineCount={2} />;
  if (delivery.error) return <p className="cds--type-body-01">Could not load the lines: {delivery.error.message}</p>;
  const lines = delivery.data.lines;
  const ids = lines.flatMap((line) => (line.sku_id ? [line.sku_id] : []));
  return (
    <Stack gap={3}>
      <p className="cds--type-label-01">Lines</p>
      <ul className="cds--type-body-01" style={{ margin: 0, paddingLeft: "1.25rem" }}>
        {lines.map((line) => (
          <li key={line.id}>
            {line.sku_id ? <SkuLink id={line.sku_id} context={{ ids, label: delivery.data.delivery_number }}>{line.description}</SkuLink> : line.description}
            {" "}× {line.qty}
          </li>
        ))}
      </ul>
    </Stack>
  );
}

function DeliveriesContent() {
  const { user } = useAuth();
  const canMutate = canMutateDeliveries(user);
  const client = useQueryClient();
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  const viewingClosed = params.get("lifecycle") === "archived";
  const locations = useQuery(referenceQueries.locations).data ?? [];
  const [createOpen, setCreateOpen] = useState(false);
  const [deliveryToRebook, setDeliveryToRebook] = useState<string | null>(null);
  const [formKey, setFormKey] = useState(0);
  const [success, setSuccess] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { confirm, confirmation } = useActionConfirmation();
  const [busy, setBusy] = useState(false);
  const openCreate = useCallback(() => setCreateOpen(true), []);

  // Refetch in place (no skeleton), the open delivery's lines included.
  const refresh = () => Promise.all([
    client.invalidateQueries({ queryKey: ["record-workspace"] }),
    client.invalidateQueries({ queryKey: ["deliveries"] }),
  ]);

  /**
   * Run one step on a delivery. It stays selected (in the closed view once delivered or
   * cancelled) and its actions stay disabled until the new status is on screen.
   */
  async function run(id: string, closes: boolean, work: () => Promise<string>, failure?: string) {
    setBusy(true);
    setError(null);
    setSuccess(null);
    try {
      const message = await work();
      setDeliveryToRebook(null);
      router.replace(`${pathname}?${recordSearch(new URLSearchParams(params.toString()), id, DEFAULT_SORT, closes)}`, { scroll: false });
      await refresh();
      setSuccess(message);
    } catch (err) {
      setDeliveryToRebook(conflictCode(err) === "delivery_rebooking_required" ? id : null);
      if (!failure) throw err;
      setError(err instanceof Error ? err.message : failure);
    } finally {
      setBusy(false);
    }
  }

  const statuses: DeliveryStatus[] = viewingClosed ? ["delivered", "cancelled"] : ["draft", "packed", "loaded"];
  const adapter = {
    resource: "deliveries",
    title: "Deliveries",
    singular: "delivery",
    plural: "deliveries",
    breadcrumb: "Warehouse",
    description: "Pack and dispatch outbound deliveries from paid invoices, laybys, or sales orders.",
    defaultSort: DEFAULT_SORT,
    lifecycle: { activeLabel: "Open", archivedLabel: "Delivered or cancelled" },
    columns: [
      { key: "delivery_number", label: "Number", sortable: true, render: (item) => item.delivery_number },
      { key: "source_number", label: "Source", sortable: true, render: deliverySource },
      { key: "customer_name", label: "Customer", sortable: true, render: (item) => item.customer_name },
      { key: "location_name", label: "Location", sortable: true, render: (item) => item.location_name },
      { key: "delivery_date", label: "Delivery date", sortable: true, render: (item) => formatDate(item.delivery_date) },
      { key: "status", label: "Status", sortable: true, render: (item) => <StatusTag status={item.status} /> },
    ],
    filters: [
      {
        key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
        options: statuses.map((value) => ({ value, label: DELIVERY_STATUS_LABELS[value] })),
      },
      {
        key: "location_id", label: "Location", type: "enum", quick: true, allLabel: "All locations",
        options: locations.map((loc) => ({ value: loc.id, label: loc.name })),
      },
      {
        key: "source_type", label: "Source type", type: "enum",
        options: Object.entries(DELIVERY_SOURCE_LABELS).map(([value, label]) => ({ value, label })),
      },
      { key: "customer_name", label: "Customer", type: "text" },
      { key: "delivery_date", label: "Delivery date", type: "date", nullable: true },
      { key: "created_at", label: "Created", type: "date" },
    ],
    actions: [],
    getTitle: (item) => item.delivery_number,
    getSubtitle: (item) => item.customer_name,
  } satisfies RecordWorkspaceAdapter<WorkspaceDeliveryRow>;

  return (
    <Stack gap={6}>
      {confirmation}
      {success ? (
        <InlineNotification kind="success" title="Done" subtitle={success} onCloseButtonClick={() => setSuccess(null)} lowContrast />
      ) : null}
      <ErrorNotice error={error} onClose={() => setError(null)} />
      <RecordWorkspace<WorkspaceDeliveryRow>
        adapter={adapter}
        onCreate={canMutate ? () => { setError(null); setFormKey((value) => value + 1); setCreateOpen(true); } : undefined}
        createLabel="New delivery"
        renderDetails={(item) => {
          const allowed = deliveryActions(item.status, canMutate);
          const canRebook = canMutate && deliveryToRebook === item.id && (item.status === "packed" || item.status === "loaded");
          const number = item.delivery_number;
          return (
            <Stack gap={5}>
              <RecordDetails>
                <RecordDetail label="Status"><StatusTag status={item.status} /></RecordDetail>
                <RecordDetail label="Source"><SourceLink row={item} /></RecordDetail>
                <RecordDetail label="Customer">{item.customer_name}</RecordDetail>
                <RecordDetail label="Location">{item.location_name}</RecordDetail>
                <RecordDetail label="Delivery date">{item.delivery_date ? formatDate(item.delivery_date) : null}</RecordDetail>
                <RecordDetail label="Cartons">{item.carton_count}</RecordDetail>
                <RecordDetail label="Loaded">{item.loaded_at ? formatDateTime(item.loaded_at) : null}</RecordDetail>
                <RecordDetail label="Carrier">{[item.carrier, item.tracking_number].filter(Boolean).join(" · ")}</RecordDetail>
                <RecordDetail label="Notes">{item.notes}</RecordDetail>
              </RecordDetails>
              <DeliveryLines id={item.id} />
              <Stack gap={3} orientation="horizontal">
                {allowed.pack ? (
                  <Button size="sm" disabled={busy} onClick={() => void run(item.id, false, async () => {
                    await packDelivery(item.id);
                    return `${number} packed.`;
                  }, "Failed to pack delivery.")}>
                    Pack
                  </Button>
                ) : null}
                {allowed.load ? (
                  <Button size="sm" disabled={busy} onClick={() => void run(item.id, false, async () => {
                    await loadDelivery(item.id);
                    return `${number} loaded.`;
                  }, "Failed to load delivery.")}>
                    Load
                  </Button>
                ) : null}
                {allowed.complete ? (
                  <Button size="sm" kind={allowed.load ? "tertiary" : "primary"} disabled={busy} onClick={() => void run(item.id, true, async () => {
                    await completeDelivery(item.id);
                    return `${number} delivered.`;
                  }, "Failed to mark delivery as delivered.")}>
                    Mark delivered
                  </Button>
                ) : null}
                {allowed.cancel || canRebook ? (
                  <Button size="sm" kind="danger--ghost" disabled={busy} onClick={(event) => confirm(event.currentTarget, {
                    heading: `Cancel ${number}?`,
                    description: canRebook
                      ? "Check that the goods are still at the warehouse. Cancel this delivery, then create it at the kit’s staging location."
                      : "Close this draft delivery. It will no longer be available to pack or load.",
                    primaryText: "Cancel delivery",
                    secondaryText: "Keep delivery",
                    danger: true,
                    onSubmit: () => run(item.id, true, async () => {
                      await cancelDelivery(item.id);
                      return `${number} cancelled.`;
                    }),
                  })}>
                    Cancel delivery
                  </Button>
                ) : null}
              </Stack>
            </Stack>
          );
        }}
      />
      {canMutate ? (
        <NewDeliveryModal
          key={formKey}
          open={createOpen}
          onOpen={openCreate}
          onClose={() => setCreateOpen(false)}
          onError={setError}
          onCreated={(created) => {
            setCreateOpen(false);
            setSuccess(`${created.delivery_number} created.`);
            void refresh();
          }}
        />
      ) : null}
    </Stack>
  );
}

export default function DeliveriesPage() {
  const { user } = useAuth();
  return (
    <Suspense>
      <DeliveriesContent key={workspaceIdentity(user)} />
    </Suspense>
  );
}
