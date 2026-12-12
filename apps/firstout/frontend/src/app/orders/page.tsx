"use client";

import { formatDate, formatDateTime } from "@/lib/dates";
import { currentForWrite } from "@/lib/query-client";
import { LoadingRegion } from "@/components/page-loading";
import {
  Button,
  Checkbox,
  InlineNotification,
  Modal,
  Select,
  SelectItem,
  SkeletonText,
  Stack,
  Tag,
  TextInput,
} from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import Link from "next/link";
import { useRef, useState } from "react";

import {
  ApiError,
  canMutateDeliveries,
  canMutateOrders,
  createPick,
  formatZarAmount,
  getSalesOrder,
  getStorefrontRefundStatus,
  listStorefrontHandoffs,
  retryStorefrontHandoff,
  requestStorefrontRefund,
  updateStorefrontCollectionStatus,
  type SalesOrderListItem,
  type StorefrontRefund,
  type StorefrontHandoff,
  type StorefrontRefundStatus,
} from "@/lib/api";
import { ErrorNotice } from "@/components/error-notice";
import { createWorkspaceTable, type WorkspaceOption } from "@/components/record-workspace";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { remainingOnOrder, SALES_ORDER_STATUS, zarToMinorUnits } from "@/lib/sales-order-state";
import { formatSourceAmount } from "@/lib/source-history";

import { ConfirmOrderModal } from "./order-dialogs";

interface OrdersContext {
  locations: readonly WorkspaceOption[];
  canMutate: boolean;
  confirm: (order: SalesOrderListItem) => void;
  createPicks: (order: SalesOrderListItem) => void;
}

const amount = (order: SalesOrderListItem, value: string | null) => formatSourceAmount(value, order);

const OrdersTable = createWorkspaceTable<SalesOrderListItem, OrdersContext>({
  id: "orders",
  title: "Sales orders",
  plural: "orders",
  singular: "order",
  source: { kind: "server", resource: "sales-orders" },
  defaultSort: "-created_at",
  getRowId: (order) => order.id,
  getRowLabel: (order) => order.so_number,
  searchPlaceholder: "Search by reference or customer",
  empty: { title: "No sales orders", description: "No sales orders have been recorded yet." },
  fields: ({ locations }) => [
    { key: "so_number", label: "Reference", type: "text" },
    { key: "customer_name", label: "Customer", type: "text" },
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: Object.entries(SALES_ORDER_STATUS).map(([value, { label }]) => ({ value, label })),
    },
    { key: "location_id", label: "Location", type: "enum", quick: true, allLabel: "All locations", options: locations },
    { key: "is_archive", label: "Imported history", type: "boolean", quick: true, allLabel: "All orders" },
    { key: "total_inc_vat", label: "Total", type: "number" },
    { key: "amount_paid", label: "Paid", type: "number" },
    { key: "balance", label: "Balance", type: "number" },
    { key: "hold_stock", label: "Holds stock", type: "boolean" },
    { key: "awaiting_stock", label: "Awaiting stock", type: "boolean" },
    { key: "created_at", label: "Created", type: "date" },
    { key: "updated_at", label: "Updated", type: "date" },
  ],
  columns: [
    {
      key: "so_number", label: "Reference", sortable: true,
      render: (order) => <Link className="cds--link" href={`/orders/${order.id}`}>{order.so_number}</Link>,
    },
    { key: "customer_name", label: "Customer", sortable: true, render: (order) => order.customer_name },
    { key: "items_label", label: "Items", render: (order) => order.items_label },
    { key: "total_inc_vat", label: "Total", numeric: true, sortable: true, render: (order) => amount(order, order.total_inc_vat) },
    { key: "amount_paid", label: "Paid", numeric: true, sortable: true, render: (order) => amount(order, order.amount_paid) },
    {
      key: "balance", label: "Balance", numeric: true, sortable: true,
      render: (order) => order.status === "invoiced"
        ? "On the invoice"
        : remainingOnOrder(order) === null ? "—" : amount(order, order.balance),
    },
    {
      key: "status", label: "Status", sortable: true,
      render: (order) => (
        <>
          <Tag size="sm" type={SALES_ORDER_STATUS[order.status].tag}>{SALES_ORDER_STATUS[order.status].label}</Tag>
          {order.is_archive ? " Imported history" : null}
        </>
      ),
    },
    { key: "created_at", label: "Created", sortable: true, render: (order) => formatDate(order.created_at) },
    {
      key: "actions", label: "Action",
      render: (order, { canMutate, confirm, createPicks }, { current }) => order.is_archive ? "Imported history" : canMutate ? (
        <Stack gap={2} orientation="horizontal">
          {order.status === "draft" ? <Button size="sm" disabled={!current} onClick={() => confirm(order)}>Confirm</Button> : null}
          {/* Deposits, invoice and cancel live on the order page, in dialogs. */}
          {order.status === "open" || order.status === "awaiting_stock" ? (
            <Button size="sm" kind="secondary" onClick={() => createPicks(order)}>Create picks</Button>
          ) : null}
        </Stack>
      ) : null,
    },
  ],
});

function selectedLineRefund(status: StorefrontRefundStatus, quantities: Record<string, string>): {
  valid: boolean;
  lines: { external_line_id: string; quantity: number }[];
  amountMinor: number;
} {
  const lines: { external_line_id: string; quantity: number }[] = [];
  let amountMinor = 0;
  for (const balance of status.line_balances) {
    const rawQuantity = quantities[balance.external_line_id] || "";
    if (!rawQuantity) continue;
    if (!/^[1-9]\d*$/.test(rawQuantity)) return { valid: false, lines: [], amountMinor: 0 };
    const quantity = Number(rawQuantity);
    if (!Number.isSafeInteger(quantity) || quantity > balance.remaining_quantity || balance.remaining_quantity <= 0) {
      return { valid: false, lines: [], amountMinor: 0 };
    }
    const base = Math.floor(balance.remaining_amount_minor / balance.remaining_quantity);
    const remainder = balance.remaining_amount_minor % balance.remaining_quantity;
    amountMinor += base * quantity + Math.min(quantity, remainder);
    lines.push({ external_line_id: balance.external_line_id, quantity });
  }
  return { valid: lines.length > 0 && Number.isSafeInteger(amountMinor) && amountMinor > 0, lines, amountMinor };
}

export default function OrdersPage() {
  const { user } = useAuth();
  const canMutate = canMutateOrders(user);
  const canRefund = user?.permissions.includes("sales.refunds") === true;
  const canCollect = canMutateDeliveries(user);
  const canReadHandoffs = canMutate || canRefund || canCollect;
  const [confirmRow, setConfirmRow] = useState<SalesOrderListItem | null>(null);
  const [retryingHandoffId, setRetryingHandoffId] = useState<string | null>(null);
  const [collectingHandoffId, setCollectingHandoffId] = useState<string | null>(null);
  const [refundHandoff, setRefundHandoff] = useState<StorefrontHandoff | null>(null);
  const [refundStatus, setRefundStatus] = useState<StorefrontRefundStatus | null>(null);
  const [refundMethod, setRefundMethod] = useState<"amount" | "lines">("amount");
  const [refundAmount, setRefundAmount] = useState("");
  const [refundLineQuantities, setRefundLineQuantities] = useState<Record<string, string>>({});
  const [refundCancelOrder, setRefundCancelOrder] = useState(false);
  const [refundSaving, setRefundSaving] = useState(false);
  const [refundIdempotencyKey, setRefundIdempotencyKey] = useState("");
  const refundViewSequence = useRef(0);
  const activeRefundHandoffId = useRef<string | null>(null);

  const client = useQueryClient();
  const [refreshKey, setRefreshKey] = useState(0);
  const [error, setError] = useState<string | null>(null);
  // Staff orders and Storefront handoffs load separately: a failing handoff call must
  // not hide the sales orders.
  const handoffsQuery = useQuery({
    queryKey: ["sales-orders", "storefront-handoffs"],
    queryFn: async () => (await listStorefrontHandoffs()).items,
    enabled: Boolean(user) && canReadHandoffs,
  });
  const locationsQuery = useQuery({ ...referenceQueries.locations, enabled: Boolean(user) });
  const handoffsCurrent = currentForWrite(handoffsQuery);
  const handoffs = handoffsQuery.data ?? [];
  const loadOrders = async () => {
    setError(null);
    setRefreshKey((key) => key + 1);
    await client.invalidateQueries({ queryKey: ["sales-orders"] });
  };
  const createPicks = (order: SalesOrderListItem) =>
    void getSalesOrder(order.id)
      .then(async (detail) => {
        for (const line of detail.lines) {
          try {
            await createPick({ sales_order_line_id: line.id });
          } catch (err) {
            if (!(err instanceof ApiError) || !err.message.toLowerCase().includes("already")) {
              throw err;
            }
          }
        }
        await loadOrders();
      })
      .catch((err) => setError(err instanceof ApiError ? err.message : "Pick failed"));

  const openRefund = (handoff: StorefrontHandoff) => {
    const sequence = ++refundViewSequence.current;
    activeRefundHandoffId.current = handoff.id;
    setRefundHandoff(handoff);
    setRefundAmount("");
    setRefundLineQuantities({});
    setRefundMethod("amount");
    setRefundCancelOrder(false);
    setRefundStatus(null);
    setError(null);
    setRefundIdempotencyKey(crypto.randomUUID());
    void getStorefrontRefundStatus(handoff.id)
      .then((status) => {
        if (refundViewSequence.current === sequence && activeRefundHandoffId.current === handoff.id) {
          setRefundStatus(status);
        }
      })
      .catch((err) => {
        if (refundViewSequence.current === sequence && activeRefundHandoffId.current === handoff.id) {
          setError(err instanceof Error ? err.message : "Could not load refund balance");
        }
      });
  };

  const closeRefund = () => {
    refundViewSequence.current += 1;
    activeRefundHandoffId.current = null;
    setRefundHandoff(null);
    setRefundStatus(null);
    setError(null);
  };

  const submitRefund = async () => {
    if (!handoffsCurrent || !refundHandoff || !refundStatus) return;
    const handoffId = refundHandoff.id;
    const sequence = refundViewSequence.current;
    const isCurrentView = () => refundViewSequence.current === sequence && activeRefundHandoffId.current === handoffId;
    const lineRefund = selectedLineRefund(refundStatus, refundLineQuantities);
    const amountMinor = refundMethod === "amount" ? zarToMinorUnits(refundAmount) : lineRefund.amountMinor;
    const refundLimit = refundStatus.invoice_id
      ? refundStatus.invoice_refund_available_minor
      : refundStatus.available_refund_minor;
    if (amountMinor === null || amountMinor <= 0 || amountMinor > refundLimit ||
      (refundStatus.invoice_id && (!refundStatus.invoice_refund_eligible || refundMethod !== "amount" || refundCancelOrder)) ||
      (refundCancelOrder && amountMinor !== refundStatus.available_refund_minor) ||
      (refundMethod === "lines" && !lineRefund.valid)) return;
    setRefundSaving(true);
    setError(null);
    try {
      const request = {
        idempotency_key: refundIdempotencyKey,
        cancel_order: refundCancelOrder,
        ...(refundMethod === "amount" ? { amount_minor: amountMinor } : { selected_lines: lineRefund.lines }),
      };
      let result: StorefrontRefund;
      try {
        result = await requestStorefrontRefund(handoffId, request);
      } catch (err) {
        if (isCurrentView()) {
          setError(err instanceof ApiError ? err.message : "Refund request could not be submitted");
        }
        return;
      }
      if (!isCurrentView()) return;

      let status: StorefrontRefundStatus;
      try {
        status = await getStorefrontRefundStatus(handoffId);
      } catch {
        if (isCurrentView()) {
          setRefundStatus((current) => current ? {
            ...current,
            items: current.items.some((item) => item.id === result.id) ? current.items : [...current.items, result],
          } : current);
          setError("Refund request was accepted, but its balance could not be refreshed. Reopen this handoff to reload its status. The current request key keeps a repeat submission of the same details idempotent.");
        }
        return;
      }
      if (!isCurrentView()) return;
      setRefundStatus({ ...status, items: status.items.some((item) => item.id === result.id)
        ? status.items : [...status.items, result] });
      setRefundAmount("");
      setRefundLineQuantities({});
      setRefundIdempotencyKey(crypto.randomUUID());
    } catch (err) {
      if (isCurrentView()) {
        setError(err instanceof ApiError ? err.message : "Refund request could not be submitted");
      }
    } finally {
      setRefundSaving(false);
    }
  };

  const refundAmountMinor = zarToMinorUnits(refundAmount);
  const availableRefundMinor = refundStatus?.available_refund_minor ?? 0;
  const refundLimitMinor = refundStatus?.invoice_id
    ? refundStatus.invoice_refund_available_minor
    : availableRefundMinor;
  const selectedRefund = refundStatus ? selectedLineRefund(refundStatus, refundLineQuantities) : null;
  const selectedAmountMinor = refundMethod === "amount" ? refundAmountMinor : selectedRefund?.amountMinor ?? null;
  const refundFormValid = Boolean(refundStatus) && selectedAmountMinor !== null && selectedAmountMinor > 0 &&
    selectedAmountMinor <= refundLimitMinor &&
    (!refundStatus?.invoice_id || (refundStatus.invoice_refund_eligible && refundMethod === "amount" && !refundCancelOrder)) &&
    (!refundCancelOrder || selectedAmountMinor === availableRefundMinor) &&
    (refundMethod !== "lines" || selectedRefund?.valid === true);

  return (
    <Stack gap={5}>
      <ErrorNotice error={error} onClose={() => setError(null)} />
      <h1>Sales orders</h1>
      <p className="cds--type-helper-text-01">
        Orders marked Imported history are read-only. Missing amounts and currency are shown as not provided in the source.
      </p>
      {canReadHandoffs ? (
        <section aria-labelledby="storefront-handoffs-heading">
          <Stack gap={3}>
            <h2 id="storefront-handoffs-heading">Storefront handoffs</h2>
            {handoffsQuery.error ? (
              <InlineNotification
                kind="error"
                title="Could not load Storefront handoffs"
                subtitle={handoffsQuery.error.message}
                hideCloseButton
                lowContrast
              />
            ) : null}
            {!handoffsQuery.error && handoffs.length === 0 && (handoffsQuery.isPending ? (
              <LoadingRegion label="Loading Storefront handoffs…">
                <SkeletonText paragraph lineCount={3} width="65%" />
              </LoadingRegion>
            ) : <p>No Storefront handoffs recorded.</p>)}
            {handoffs.map((handoff) => (
              <Stack
                key={handoff.id}
                gap={2}
                orientation="horizontal"
                className="storefront-handoff-row"
              >
                <span>
                  {handoff.external_order_id} · {handoff.status} · {handoff.fulfillment_type} · {handoff.fulfillment_status} · received {formatDateTime(handoff.created_at)}
                  {handoff.failure_code ? ` · ${handoff.failure_code}` : ""}
                  {` · attempts ${handoff.attempt_count} · ${handoff.correlation_id}`}
                </span>
                {canMutate && handoff.status !== "imported" && handoff.status !== "processing" ? (
                  <Button
                    size="sm"
                    kind="secondary"
                    disabled={!handoffsCurrent || retryingHandoffId === handoff.id}
                    onClick={() => {
                      setRetryingHandoffId(handoff.id);
                      void retryStorefrontHandoff(handoff.id)
                        .then(async () => {
                          await loadOrders();
                        })
                        .catch((err) =>
                          setError(err instanceof ApiError ? err.message : "Storefront retry failed"),
                        )
                        .finally(() => setRetryingHandoffId(null));
                    }}
                  >
                    Retry
                  </Button>
                ) : null}
                {canCollect && handoff.status === "imported" && handoff.fulfillment_type === "collection" && handoff.fulfillment_status === "confirmed" ? (
                  <Button
                    size="sm"
                    kind="secondary"
                    disabled={!handoffsCurrent || collectingHandoffId === handoff.id}
                    onClick={() => {
                      setCollectingHandoffId(handoff.id);
                      void updateStorefrontCollectionStatus(handoff.id, "ready_for_collection")
                        .then(async () => {
                          await loadOrders();
                        })
                        .catch((err) =>
                          setError(err instanceof ApiError ? err.message : "Collection status could not be updated"),
                        )
                        .finally(() => setCollectingHandoffId(null));
                    }}
                  >
                    Ready for collection
                  </Button>
                ) : null}
                {canCollect && handoff.status === "imported" && handoff.fulfillment_type === "collection" && handoff.fulfillment_status === "ready_for_collection" ? (
                  <Button
                    size="sm"
                    kind="secondary"
                    disabled={!handoffsCurrent || collectingHandoffId === handoff.id}
                    onClick={() => {
                      setCollectingHandoffId(handoff.id);
                      void updateStorefrontCollectionStatus(handoff.id, "collected")
                        .then(async () => {
                          await loadOrders();
                        })
                        .catch((err) =>
                          setError(err instanceof ApiError ? err.message : "Collection status could not be updated"),
                        )
                        .finally(() => setCollectingHandoffId(null));
                    }}
                  >
                    Collected
                  </Button>
                ) : null}
                {canRefund && handoff.status === "imported" ? (
                  <Button size="sm" kind="secondary" disabled={!handoffsCurrent} onClick={() => openRefund(handoff)}>
                    Refund
                  </Button>
                ) : null}
              </Stack>
            ))}
          </Stack>
        </section>
      ) : null}
      <OrdersTable
        refreshKey={refreshKey}
        context={{
          locations: (locationsQuery.data ?? []).map((location) => ({ value: location.id, label: location.name })),
          canMutate,
          confirm: (order) => { setError(null); setConfirmRow(order); },
          createPicks,
        }}
      />
      <ConfirmOrderModal
        order={confirmRow}
        onClose={() => setConfirmRow(null)}
        onConfirmed={async () => {
          setConfirmRow(null);
          await loadOrders();
        }}
      />
      <Modal
        open={Boolean(refundHandoff && handoffs.some((entry) => entry.id === refundHandoff.id))}
        modalHeading={`Storefront refund${refundHandoff ? ` · ${refundHandoff.external_order_id}` : ""}`}
        primaryButtonText={refundSaving ? "Submitting…" : "Request refund"}
        secondaryButtonText="Close"
        primaryButtonDisabled={!handoffsCurrent || refundSaving || !refundFormValid}
        onRequestClose={closeRefund}
        onRequestSubmit={() => void submitRefund()}
      >
        <Stack gap={4}>
          {!refundStatus && !error ? <p role="status">Loading captured and reserved refund balance…</p> : null}
          {refundStatus ? <>
            <p>Captured: {formatZarAmount((refundStatus.captured_amount_minor / 100).toFixed(2))}</p>
            <p>Already refunded: {formatZarAmount((refundStatus.confirmed_refund_minor / 100).toFixed(2))}</p>
            <p>Reserved or unresolved: {formatZarAmount((refundStatus.reserved_refund_minor / 100).toFixed(2))}</p>
            <p>Available to request: {formatZarAmount((availableRefundMinor / 100).toFixed(2))}</p>
            {refundStatus.invoice_id ? <p>Accepted-return credit available: {formatZarAmount((refundStatus.invoice_refund_available_minor / 100).toFixed(2))}</p> : null}
            {refundStatus.invoice_id ? <InlineNotification
              kind={refundStatus.invoice_refund_eligible ? "warning" : "error"}
              title={refundStatus.invoice_refund_eligible ? "Refund after accepted return" : "No eligible return credit"}
              subtitle={refundStatus.invoice_refund_eligible
                ? "Only an amount refund backed by a completed accepted return credit note is available. This does not cancel the order or restock items."
                : "An invoiced refund requires a completed accepted return and credit note. No automatic refund can be requested yet."}
              hideCloseButton
            /> : null}
            {!refundStatus.invoice_id ? <Select
              id="storefront-refund-method"
              labelText="Refund selection"
              value={refundMethod}
              onChange={(event) => {
                setRefundMethod(event.target.value === "lines" ? "lines" : "amount");
                setRefundAmount("");
                setRefundLineQuantities({});
              }}
            >
              <SelectItem value="amount" text="Enter an amount" />
              <SelectItem value="lines" text="Select item quantities" />
            </Select> : null}
            {refundMethod === "amount" ? <TextInput
              id="storefront-refund-amount"
              labelText="Refund amount (ZAR)"
              placeholder="0.00"
              value={refundAmount}
              onChange={(event) => setRefundAmount(event.target.value)}
              helperText={refundStatus.invoice_id
                ? `Enter an amount up to the completed return credit balance of ${formatZarAmount((refundLimitMinor / 100).toFixed(2))}. Pending and unknown refunds reserve the balance.`
                : "Enter a positive amount with up to two decimal places. Pending and unknown refunds reserve the balance."}
            /> : <Stack gap={3}>
              {refundStatus.line_balances.map((line) => <Stack key={line.external_line_id} gap={1}>
                <p>{line.title}{line.sku ? ` · ${line.sku}` : ""}</p>
                <p>Remaining: {line.remaining_quantity} of {line.original_quantity} · {formatZarAmount((line.remaining_amount_minor / 100).toFixed(2))}</p>
                <TextInput
                  id={`storefront-refund-line-${line.external_line_id}`}
                  type="number"
                  min={0}
                  max={line.remaining_quantity}
                  step={1}
                  labelText={`Quantity to refund · ${line.title}`}
                  value={refundLineQuantities[line.external_line_id] || ""}
                  onChange={(event) => setRefundLineQuantities((current) => ({
                    ...current,
                    [line.external_line_id]: event.target.value,
                  }))}
                />
              </Stack>)}
              {selectedRefund?.valid ? <p>Selected item refund: {formatZarAmount((selectedRefund.amountMinor / 100).toFixed(2))}</p> : null}
              {refundStatus.line_balances.length === 0 ? <p>No refundable item quantities remain.</p> : null}
              <p>Selected quantity is priced from the original captured item snapshot and remaining line balance. Use amount selection for delivery charges.</p>
            </Stack>}
            {!refundStatus.invoice_id ? <Checkbox
              id="storefront-refund-cancel-order"
              labelText="Also request eligible order cancellation"
              checked={refundCancelOrder}
              onChange={(_, { checked }) => setRefundCancelOrder(checked)}
            /> : null}
            {!refundStatus.invoice_id && refundCancelOrder ? <p>Cancellation requires refunding the full remaining balance. Stock is released only after Firstout confirms the physical cancellation separately.</p> : null}
            <div aria-live="polite">
              {refundStatus.items.map((item) => <p key={item.id}>
                {formatZarAmount((item.amount_minor / 100).toFixed(2))} · {item.status}
                {item.provider_result_code ? ` · Paystack ${item.provider_result_code}` : ""}
              </p>)}
            </div>
          </> : null}
        </Stack>
      </Modal>
    </Stack>
  );
}
