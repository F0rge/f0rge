"use client";

import { formatDateTime } from "@/lib/dates";
import {
  Button,
  ComboBox,
  InlineNotification,
  Modal,
  NumberInput,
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
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";

import { ErrorNotice } from "@/components/error-notice";
import {
  RecordDetail,
  RecordDetails,
  RecordWorkspace,
  type RecordWorkspaceAdapter,
} from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import { apiMessage, useAction } from "@/hooks/use-action";
import { usePageError } from "@/hooks/use-page-error";
import {
  canMutatePicks,
  createPick,
  type PickPreview,
  type SkuOption,
  type WorkspacePickRow,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { PICK_STATUS_LABELS, pickStatusTagType, type PickStatus } from "@/lib/picks";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { pickDetailQuery, pickPreviewQuery } from "@/lib/pick-queries";
import { referenceQueries } from "@/lib/queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import { pickQty } from "@/lib/warehouse";

const SOURCE_LABELS: Record<WorkspacePickRow["source_type"], string> = {
  till: "Till",
  invoice: "Invoice",
  layby: "Layby",
  sales_order: "Sales order",
};

function skuItemToString(item: SkuOption | null): string {
  return item ? `${item.our_ref} — ${item.name}` : "";
}

function shouldFilterSku({ item, inputValue }: { item: SkuOption; inputValue: string | null }): boolean {
  return !inputValue || skuItemToString(item).toLowerCase().includes(inputValue.toLowerCase());
}

function StatusTag({ status }: { status: PickStatus }) {
  return <Tag type={pickStatusTagType(status)} size="sm">{PICK_STATUS_LABELS[status]}</Tag>;
}

// Staged is a pick's last step; staged and cancelled picks are Closed.
const CLOSED: readonly PickStatus[] = ["staged", "cancelled"];
const statusOptions = (closed: boolean) => (Object.keys(PICK_STATUS_LABELS) as PickStatus[])
  .filter((status) => CLOSED.includes(status) === closed)
  .map((value) => ({ value, label: PICK_STATUS_LABELS[value] }));

const picksAdapter = (viewingClosed: boolean) => ({
  resource: "picks",
  title: "Picks",
  singular: "pick",
  breadcrumb: "Warehouse",
  description: "Allocate kit components or reserved sales-order lines across locations.",
  defaultSort: "-created_at",
  lifecycle: { activeLabel: "To pick", archivedLabel: "Staged or cancelled" },
  columns: [
    { key: "number", label: "Pick", sortable: true, render: (item) => item.number },
    { key: "item_label", label: "Item", sortable: true, render: (item) => item.item_label },
    { key: "kit_qty", label: "Qty", numeric: true, render: (item) => pickQty(item) },
    { key: "customer_name", label: "Customer", sortable: true, render: (item) => item.customer_name ?? "—" },
    { key: "status", label: "Status", sortable: true, render: (item) => <StatusTag status={item.status} /> },
    { key: "created_at", label: "Created", sortable: true, render: (item) => formatDateTime(item.created_at) },
  ],
  filters: [
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: statusOptions(viewingClosed),
    },
    {
      key: "source_type", label: "Source", type: "enum", quick: true, allLabel: "All sources",
      options: Object.entries(SOURCE_LABELS).map(([value, label]) => ({ value, label })),
    },
    { key: "customer_name", label: "Customer", type: "text", nullable: true },
    { key: "created_at", label: "Created", type: "date" },
  ],
  actions: [],
  getTitle: (item) => item.number,
  getSubtitle: (item) => item.item_label,
}) satisfies RecordWorkspaceAdapter<WorkspacePickRow>;

function PickDetails({ pick }: { pick: WorkspacePickRow }) {
  const context = { ids: pick.lines.map((line) => line.sku_id), label: pick.number };
  return (
    <Stack gap={5}>
      <RecordDetails>
        <RecordDetail label="Status"><StatusTag status={pick.status} /></RecordDetail>
        <RecordDetail label="Item">
          {pick.kit_sku_id ? (
            <><SkuLink id={pick.kit_sku_id}>{pick.kit_sku_our_ref ?? "Kit"}</SkuLink> {pick.kit_sku_name}</>
          ) : pick.item_label}
        </RecordDetail>
        <RecordDetail label="Qty">{pickQty(pick)}</RecordDetail>
        <RecordDetail label="Customer">{pick.customer_name}</RecordDetail>
        <RecordDetail label="Source">{SOURCE_LABELS[pick.source_type]}</RecordDetail>
        <RecordDetail label="Created">{formatDateTime(pick.created_at)}</RecordDetail>
        {pick.needs_confirm ? <RecordDetail label="Split">Splits across locations and needs confirmation</RecordDetail> : null}
      </RecordDetails>
      {pick.lines.length ? (
        <Table size="sm" aria-label={`${pick.number} lines`}>
          <TableHead>
            <TableRow>
              <TableHeader>Component</TableHeader>
              <TableHeader>Needed</TableHeader>
              <TableHeader>Allocated</TableHeader>
              <TableHeader>Short</TableHeader>
            </TableRow>
          </TableHead>
          <TableBody>
            {pick.lines.map((line) => (
              <TableRow key={line.sku_id}>
                <TableCell>
                  <SkuLink id={line.sku_id} context={context}>{line.sku_our_ref}</SkuLink>
                  <div className="firstout-muted-text">{line.sku_name}</div>
                </TableCell>
                <TableCell>{line.qty_needed}</TableCell>
                <TableCell>{line.qty_allocated}</TableCell>
                <TableCell>{line.qty_short || "—"}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : null}
      <div>
        <Button as={Link} size="sm" href={`/picks/${pick.id}`}>Open pick</Button>
      </div>
    </Stack>
  );
}

function PicksContent() {
  const router = useRouter();
  const searchParams = useSearchParams();
  const { user } = useAuth();
  const canMutate = canMutatePicks(user);
  const client = useQueryClient();
  const [createOpen, setCreateOpen] = useState(false);
  const [skuId, setSkuId] = useState("");
  const [qty, setQty] = useState<number | "">(1);
  const prefillConsumed = useRef(false);

  const skusQuery = useQuery({ ...referenceQueries.skus, enabled: Boolean(user) && createOpen });
  const { error, setError } = usePageError(skusQuery.error, "Failed to load kits.");
  const [saving, run] = useAction(setError);
  const kits = useMemo(() => (skusQuery.data ?? []).filter((sku) => sku.is_kit), [skusQuery.data]);
  const selectedSku = kits.find((sku) => sku.id === skuId) ?? null;
  const numericQty = typeof qty === "number" ? qty : 0;

  // The till's kit-pick prompt links here with ?prefill_sku=&qty= (never ?sku=, which opens the SKU panel).
  useEffect(() => {
    if (!canMutate || prefillConsumed.current) return;
    const skuPrefill = searchParams.get("prefill_sku");
    const qtyPrefill = Number(searchParams.get("qty") ?? "");
    if (!skuPrefill) return;
    prefillConsumed.current = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes the prefill from the URL once
    setSkuId(skuPrefill);
    setQty(Number.isFinite(qtyPrefill) && qtyPrefill > 0 ? qtyPrefill : 1);
    setCreateOpen(true);
    const next = new URLSearchParams(searchParams.toString());
    next.delete("prefill_sku");
    next.delete("qty");
    const qs = next.toString();
    router.replace(qs ? `/picks?${qs}` : "/picks");
  }, [canMutate, searchParams, router]);

  const previewEnabled = canMutate && createOpen && Boolean(selectedSku) && Number.isInteger(numericQty) && numericQty >= 1;
  const previewQuery = useQuery({
    ...pickPreviewQuery(skuId, numericQty),
    enabled: previewEnabled,
  });
  const preview: PickPreview | null = previewEnabled && !isAccessDenied(previewQuery.error) ? previewQuery.data ?? null : null;
  const canCreate = previewEnabled && currentForWrite(skusQuery) && currentForWrite(previewQuery) && !saving;
  const failedReads = [skusQuery, ...(previewEnabled ? [previewQuery] : [])].filter((query) => query.isError);

  async function handleCreate() {
    if (!canCreate) return;
    await run(async () => {
      const created = await createPick({ sku_id: skuId, qty: numericQty });
      client.setQueryData(pickDetailQuery(created.id).queryKey, created);
      setCreateOpen(false);
      setSkuId("");
      setQty(1);
      router.push(`/picks/${created.id}`);
    }, apiMessage("Failed to create pick."));
  }

  return (
    <Stack gap={6}>
      <ErrorNotice error={error} onClose={() => setError(null)} />
      <RecordWorkspace<WorkspacePickRow>
        adapter={picksAdapter(searchParams.get("lifecycle") === "archived")}
        onCreate={canMutate ? () => { setError(null); setCreateOpen(true); } : undefined}
        createLabel="New pick"
        renderDetails={(item) => <PickDetails pick={item} />}
      />
      <Modal
        open={createOpen}
        modalHeading="New pick"
        primaryButtonText={saving ? "Creating…" : "Create pick"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!canCreate}
        onRequestClose={() => setCreateOpen(false)}
        onRequestSubmit={() => void handleCreate()}
      >
        <Stack gap={5}>
          <ComboBox
            id="pick-kit"
            titleText="Kit SKU"
            placeholder="Search kit…"
            items={kits}
            itemToString={skuItemToString}
            selectedItem={selectedSku}
            shouldFilterItem={shouldFilterSku}
            onChange={({ selectedItem }) => setSkuId(selectedItem?.id ?? "")}
          />
          <NumberInput
            id="pick-qty"
            label="Quantity"
            min={1}
            step={1}
            value={qty}
            onChange={(_, { value }) => {
              setQty(value === "" ? "" : typeof value === "number" ? value : Number(value));
            }}
          />
          {failedReads.length > 0 && (
            <Stack gap={3}>
              <InlineNotification kind="error" title="Could not load pick options" subtitle={failedReads[0].error?.message} hideCloseButton lowContrast />
              <Button kind="secondary" onClick={() => failedReads.forEach((query) => { void query.refetch(); })}>Try again</Button>
            </Stack>
          )}
          {preview?.needs_confirm ? (
            <InlineNotification
              kind="warning"
              title="Split pick"
              subtitle="This allocation splits a kit across locations and will need confirmation."
              hideCloseButton
              lowContrast
            />
          ) : null}
          {preview?.has_short_line ? (
            <InlineNotification
              kind="error"
              title="Short pick"
              subtitle="Not enough component stock to fill this kit quantity."
              hideCloseButton
              lowContrast
            />
          ) : null}
        </Stack>
      </Modal>
    </Stack>
  );
}

export default function PicksPage() {
  const { user } = useAuth();
  return (
    <Suspense>
      <PicksContent key={workspaceIdentity(user)} />
    </Suspense>
  );
}
