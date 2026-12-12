"use client";

import { formatDateTime } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import {
  Button,
  InlineNotification,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
} from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { Suspense, useState } from "react";

import { ErrorNotice } from "@/components/error-notice";
import {
  RecordDetail,
  RecordDetails,
  RecordWorkspace,
  type RecordWorkspaceAdapter,
} from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import { useLocationBins } from "@/hooks/use-location-bins";
import {
  TRANSFER_STATUS_LABELS,
  cancelTransfer,
  canReceiveTransfer,
  canTransfer,
  dispatchTransfer,
  downloadTransferPdf,
  receiveTransfer,
  type TransferStatus,
  type WorkspaceTransferRow,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { formatQuantity } from "@/lib/quantity";
import { referenceQueries } from "@/lib/queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import { TRANSFER_STATUS_TAGS, fullQtyReceivePayload, recordSearch, transferActions } from "@/lib/warehouse";
import { NewTransferModal } from "./new-transfer-modal";

const DEFAULT_SORT = "-updated_at";

function StatusTag({ status }: { status: TransferStatus }) {
  return <Tag size="sm" type={TRANSFER_STATUS_TAGS[status]}>{TRANSFER_STATUS_LABELS[status]}</Tag>;
}

function items(row: WorkspaceTransferRow): string {
  const units = Number(row.total_qty);
  return `${formatQuantity(units)} ${units === 1 ? "unit" : "units"} · ${row.line_count} ${row.line_count === 1 ? "line" : "lines"}`;
}

function TransferLines({ transfer }: { transfer: WorkspaceTransferRow }) {
  const from = useLocationBins(transfer.from_location_id).bins;
  const to = useLocationBins(transfer.to_location_id).bins;
  const code = (bins: typeof from, id: string | null) => (id ? bins.find((bin) => bin.id === id)?.code ?? "…" : "Default");
  const context = { ids: transfer.lines.map((line) => line.sku_id), label: transfer.transfer_number };
  return (
    <Table size="sm" aria-label={`${transfer.transfer_number} lines`}>
      <TableHead>
        <TableRow>
          <TableHeader>SKU</TableHeader>
          <TableHeader>Qty</TableHeader>
          <TableHeader>From bin</TableHeader>
          <TableHeader>To bin</TableHeader>
        </TableRow>
      </TableHead>
      <TableBody>
        {transfer.lines.map((line) => (
          <TableRow key={line.id}>
            <TableCell>
              <SkuLink id={line.sku_id} context={context}>{line.sku_our_ref}</SkuLink>
              <div className="firstout-muted-text">{line.sku_name}</div>
            </TableCell>
            <TableCell>{formatQuantity(line.qty_dispatched)}</TableCell>
            <TableCell>{code(from, line.from_bin_id)}</TableCell>
            <TableCell>{code(to, line.to_bin_id)}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

function TransfersContent() {
  const { user } = useAuth();
  const canXfer = canTransfer(user);
  const canRecvXfer = canReceiveTransfer(user);
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  const viewingClosed = params.get("lifecycle") === "archived";
  const locations = useQuery(referenceQueries.locations).data ?? [];
  const client = useQueryClient();
  const [createOpen, setCreateOpen] = useState(false);
  const [success, setSuccess] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { confirm, confirmation } = useActionConfirmation();
  const [busy, setBusy] = useState(false);

  // Refetch in place (no skeleton), stock figures included.
  const refresh = () => Promise.all([
    client.invalidateQueries({ queryKey: ["record-workspace"] }),
    client.invalidateQueries({ queryKey: ["inventory"] }),
  ]);

  /**
   * Run one action on a transfer. A stock move keeps that transfer selected (in the closed
   * view when it closes it) and keeps actions disabled until its new status is on screen.
   */
  async function run(work: () => Promise<string>, moved?: { id: string; closes: boolean }) {
    setBusy(true);
    setError(null);
    setSuccess(null);
    try {
      const message = await work();
      if (moved) {
        const search = recordSearch(new URLSearchParams(params.toString()), moved.id, DEFAULT_SORT, moved.closes);
        router.replace(`${pathname}?${search}`, { scroll: false });
        await refresh();
      }
      setSuccess(message);
    } catch (err) {
      if (moved) throw err;
      setError(err instanceof Error ? err.message : "Transfer action failed.");
    } finally {
      setBusy(false);
    }
  }

  // Archived locations too: old transfers still name them.
  const locationOptions = locations.map((loc) => ({ value: loc.id, label: loc.name }));
  const adapter = {
    resource: "transfers",
    title: "Transfers",
    singular: "transfer",
    breadcrumb: "Warehouse",
    description: "Stock moves between locations: dispatch takes stock from the source, receive adds it at the destination.",
    defaultSort: DEFAULT_SORT,
    lifecycle: { activeLabel: "Open", archivedLabel: "Received or cancelled" },
    columns: [
      { key: "transfer_number", label: "Number", sortable: true, render: (item) => item.transfer_number },
      { key: "from_location_name", label: "From", sortable: true, render: (item) => item.from_location_name },
      { key: "to_location_name", label: "To", sortable: true, render: (item) => item.to_location_name },
      { key: "total_qty", label: "Items", sortable: true, render: items },
      { key: "status", label: "Status", sortable: true, render: (item) => <StatusTag status={item.status} /> },
      { key: "updated_at", label: "Updated", sortable: true, render: (item) => formatDateTime(item.updated_at) },
    ],
    filters: [
      {
        key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
        options: (viewingClosed ? (["received", "cancelled"] as const) : (["draft", "in_transit"] as const))
          .map((value) => ({ value, label: TRANSFER_STATUS_LABELS[value] })),
      },
      { key: "from_location_id", label: "From location", type: "enum", quick: true, allLabel: "All sources", options: locationOptions },
      { key: "to_location_id", label: "To location", type: "enum", quick: true, allLabel: "All destinations", options: locationOptions },
      { key: "transfer_number", label: "Number", type: "text" },
      { key: "dispatched_at", label: "Dispatched", type: "date", nullable: true },
      { key: "received_at", label: "Received", type: "date", nullable: true },
      { key: "updated_at", label: "Updated", type: "date" },
      { key: "created_at", label: "Created", type: "date" },
    ],
    actions: [],
    getTitle: (item) => item.transfer_number,
    getSubtitle: (item) => `${item.from_location_name} → ${item.to_location_name}`,
  } satisfies RecordWorkspaceAdapter<WorkspaceTransferRow>;

  return (
    <Stack gap={6}>
      {confirmation}
      {!canXfer && !canRecvXfer ? (
        <InlineNotification
          kind="info"
          title="View only"
          subtitle="You can list transfers and download notes. Create and dispatch need owner or warehouse. Receive needs owner, warehouse, or till."
          hideCloseButton
          lowContrast
        />
      ) : !canXfer ? (
        <InlineNotification
          kind="info"
          title="Inbound receive"
          subtitle="Till cannot create or dispatch. Select an in-transit transfer to receive it. Destination stock updates only after receive."
          hideCloseButton
          lowContrast
        />
      ) : null}
      {success ? (
        <InlineNotification kind="success" title="Done" subtitle={success} onCloseButtonClick={() => setSuccess(null)} lowContrast />
      ) : null}
      <ErrorNotice error={error} onClose={() => setError(null)} />
      <RecordWorkspace<WorkspaceTransferRow>
        adapter={adapter}
        onCreate={canXfer ? () => { setError(null); setCreateOpen(true); } : undefined}
        createLabel="New transfer"
        renderDetails={(item) => {
          const allowed = transferActions(item, user);
          return (
            <Stack gap={5}>
              <RecordDetails>
                <RecordDetail label="Status"><StatusTag status={item.status} /></RecordDetail>
                <RecordDetail label="Route">{item.from_location_name} → {item.to_location_name}</RecordDetail>
                <RecordDetail label="Items">{items(item)}</RecordDetail>
                <RecordDetail label="Notes">{item.notes}</RecordDetail>
                <RecordDetail label="Created">{formatDateTime(item.created_at)}</RecordDetail>
                <RecordDetail label="Dispatched">{item.dispatched_at ? formatDateTime(item.dispatched_at) : null}</RecordDetail>
                <RecordDetail label="Received">
                  {item.received_at
                    ? `${formatDateTime(item.received_at)}${item.received_display_name ? ` · ${item.received_display_name}` : ""}`
                    : null}
                </RecordDetail>
              </RecordDetails>
              <TransferLines transfer={item} />
              <Stack gap={3} orientation="horizontal">
                {allowed.dispatch ? (
                  <Button size="sm" disabled={busy} onClick={(event) => confirm(event.currentTarget, {
                    heading: `Dispatch ${item.transfer_number}?`,
                    description: `Remove the dispatched quantities from ${item.from_location_name}. Stock will be added to ${item.to_location_name} on receipt.`,
                    primaryText: "Dispatch transfer",
                    onSubmit: () => run(async () => {
                        const dispatched = await dispatchTransfer(item.id);
                        return `${dispatched.transfer_number} dispatched. Source stock decreased. Destination stock updates only after receive.`;
                      }, { id: item.id, closes: false }),
                  })}>
                    Dispatch
                  </Button>
                ) : null}
                {allowed.receive ? (
                  <Button size="sm" disabled={busy} onClick={(event) => confirm(event.currentTarget, {
                    heading: `Receive ${item.transfer_number}?`,
                    description: `Receive all dispatched quantities into ${item.to_location_name} and close the transfer.`,
                    primaryText: "Receive transfer",
                    onSubmit: () => run(async () => {
                        const received = await receiveTransfer(item.id, fullQtyReceivePayload(item));
                        const who = received.received_display_name ? ` Received by ${received.received_display_name}.` : "";
                        return `${received.transfer_number} received. Destination stock updated.${who}`;
                      }, { id: item.id, closes: true }),
                  })}>
                    Receive
                  </Button>
                ) : null}
                {allowed.pdf ? (
                  <Button kind="ghost" size="sm" disabled={busy} onClick={() => void run(async () => {
                    await downloadTransferPdf(item.id, item.transfer_number);
                    return `Downloaded ${item.transfer_number} transfer note.`;
                  })}>
                    Download PDF
                  </Button>
                ) : null}
                {allowed.cancel ? (
                  <Button kind="danger--ghost" size="sm" disabled={busy} onClick={(event) => confirm(event.currentTarget, {
                    heading: `Cancel ${item.transfer_number}?`,
                    description: item.status === "in_transit"
                        ? `Return the dispatched stock to ${item.from_location_name} and close the transfer.`
                        : "Close this draft transfer without moving stock.",
                    primaryText: "Cancel transfer",
                    danger: true,
                    secondaryText: "Keep transfer",
                    onSubmit: () => run(async () => {
                        const cancelled = await cancelTransfer(item.id);
                        return `${cancelled.transfer_number} cancelled.`;
                      }, { id: item.id, closes: true }),
                  })}>
                    Cancel transfer
                  </Button>
                ) : null}
              </Stack>
            </Stack>
          );
        }}
      />
      {canXfer ? (
        <NewTransferModal
          open={createOpen}
          onClose={() => setCreateOpen(false)}
          onError={setError}
          onCreated={(created) => {
            setCreateOpen(false);
            setSuccess(`${created.transfer_number} saved as draft. Destination stock is unchanged until the destination receives this transfer.`);
            void refresh();
          }}
        />
      ) : null}
    </Stack>
  );
}

export default function TransfersPage() {
  const { user } = useAuth();
  return (
    <Suspense>
      <TransfersContent key={workspaceIdentity(user)} />
    </Suspense>
  );
}
