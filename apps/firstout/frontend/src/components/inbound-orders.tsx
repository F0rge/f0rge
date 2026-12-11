"use client";

import { formatDate } from "@/lib/dates";
import {
  SkeletonText,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
} from "@carbon/react";
import { useQuery } from "@tanstack/react-query";

import { statusPresentation } from "@/components/purchase-orders/selected-order";
import { RecordDetail, RecordDetails, type RecordWorkspaceAdapter } from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import {
  PO_STATUS_LABELS,
  getPurchaseOrder,
  type PurchaseOrderStatus,
  type WorkspaceInboundOrderRow,
} from "@/lib/api";
import { formatExpectedCartons } from "@/lib/carton-helpers";
import { formatQuantity } from "@/lib/quantity";
import { referenceQueries } from "@/lib/queries";
import { inboundStatusOptions } from "@/lib/warehouse";

export function PoStatusTag({ status }: { status: PurchaseOrderStatus }) {
  return <Tag size="sm" type={statusPresentation(status).tag}>{PO_STATUS_LABELS[status]}</Tag>;
}

/** Transit and Receive list the same purchase orders: In transit (on water or landed) / Received. */
export function inboundOrdersAdapter({ title, description, viewingReceived }: {
  title: string;
  description: string;
  viewingReceived: boolean;
}) {
  return {
    resource: "inbound-orders",
    title,
    singular: "purchase order",
    plural: "purchase orders",
    breadcrumb: "Warehouse",
    description,
    defaultSort: "-created_at",
    lifecycle: { activeLabel: "In transit", archivedLabel: "Received" },
    columns: [
      { key: "po_number", label: "PO", sortable: true, render: (item) => item.po_number },
      { key: "supplier_name", label: "Supplier", sortable: true, render: (item) => item.supplier_name },
      { key: "status", label: "Status", sortable: true, render: (item) => <PoStatusTag status={item.status} /> },
      { key: "line_count", label: "Lines", numeric: true, sortable: true, render: (item) => item.line_count },
      ...(viewingReceived
        ? [{ key: "received_at", label: "Received", sortable: true, render: (item: WorkspaceInboundOrderRow) => formatDate(item.received_at) }]
        : [
            { key: "on_water_at", label: "On water", sortable: true, render: (item: WorkspaceInboundOrderRow) => formatDate(item.on_water_at) },
            { key: "landed_at", label: "Landed", sortable: true, render: (item: WorkspaceInboundOrderRow) => formatDate(item.landed_at) },
          ]),
    ],
    filters: [
      { key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses", options: inboundStatusOptions(viewingReceived) },
      { key: "supplier_name", label: "Supplier", type: "text" },
      { key: "supplier_ref", label: "Supplier ref", type: "text", nullable: true },
      { key: "on_water_at", label: "On water", type: "date", nullable: true },
      { key: "landed_at", label: "Landed", type: "date", nullable: true },
      { key: "received_at", label: "Received", type: "date", nullable: true },
    ],
    actions: [],
    getTitle: (item) => item.po_number,
    getSubtitle: (item) => [item.supplier_name, item.supplier_ref].filter(Boolean).join(" · "),
  } satisfies RecordWorkspaceAdapter<WorkspaceInboundOrderRow>;
}

export function InboundOrderSummary({ order, receivedInto }: { order: WorkspaceInboundOrderRow; receivedInto?: string }) {
  return (
    <RecordDetails>
      <RecordDetail label="Status"><PoStatusTag status={order.status} /></RecordDetail>
      <RecordDetail label="Supplier">{order.supplier_name}</RecordDetail>
      <RecordDetail label="Supplier ref">{order.supplier_ref}</RecordDetail>
      <RecordDetail label="Ordered">{order.ordered_at ? formatDate(order.ordered_at) : null}</RecordDetail>
      <RecordDetail label="On water">{order.on_water_at ? formatDate(order.on_water_at) : null}</RecordDetail>
      <RecordDetail label="Landed">{order.landed_at ? formatDate(order.landed_at) : null}</RecordDetail>
      {order.received_at ? (
        <RecordDetail label="Received">{formatDate(order.received_at)}{receivedInto ? ` into ${receivedInto}` : ""}</RecordDetail>
      ) : null}
    </RecordDetails>
  );
}

/** The order's lines (from GET /purchase-orders/{id}) and the cartons to expect. */
export function InboundOrderLines({ id }: { id: string }) {
  const order = useQuery({ queryKey: ["purchase-orders", "detail", id], queryFn: () => getPurchaseOrder(id) });
  // Archived SKUs too: their carton counts still apply to an order raised before archiving.
  const skus = useQuery(referenceQueries.allSkus);
  if (order.isPending) return <SkeletonText paragraph lineCount={3} />;
  if (order.error) return <p className="cds--type-body-01">Could not load the lines: {order.error.message}</p>;
  const lines = order.data.lines;
  const context = { ids: lines.flatMap((line) => (line.sku_id ? [line.sku_id] : [])), label: order.data.po_number };
  return (
    <Stack gap={3}>
      <p className="cds--type-body-01">{skus.data ? formatExpectedCartons(order.data, skus.data) : "Expected cartons: …"}</p>
      <Table size="sm" aria-label={`${order.data.po_number} lines`}>
        <TableHead>
          <TableRow>
            <TableHeader>SKU</TableHeader>
            <TableHeader>Qty</TableHeader>
          </TableRow>
        </TableHead>
        <TableBody>
          {lines.map((line) => (
            <TableRow key={line.id}>
              <TableCell>
                {line.sku_id ? <SkuLink id={line.sku_id} context={context}>{line.our_ref ?? line.name}</SkuLink> : (line.our_ref ?? "Needs SKU")}
                <div className="firstout-muted-text">{line.name}</div>
              </TableCell>
              <TableCell>{formatQuantity(line.qty)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Stack>
  );
}
