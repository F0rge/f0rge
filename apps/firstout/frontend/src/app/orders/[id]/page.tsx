"use client";

import { formatDate } from "@/lib/dates";
import { Button, Select, SelectItem, Stack, Tag, TextInput } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { createDocumentPage, type DocumentPageProps } from "@/components/document-page/document-page";
import { DocumentNotice, DocumentTable, DocumentUnavailable, plural, SummaryRow } from "@/components/document-page/document-parts";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import { SkuLink } from "@/components/sku-link";
import {
  addSalesOrderPayment,
  cancelSalesOrder,
  getSalesOrder,
  remainderInvoiceSalesOrder,
  type SalesOrder,
} from "@/lib/api";
import { referenceQueries } from "@/lib/queries";
import {
  depositProblem,
  invoiceLinkLabel,
  lineStock,
  remainingOnOrder,
  SALES_ORDER_STATUS,
  salesOrderActions,
} from "@/lib/sales-order-state";
import { formatSourceAmount } from "@/lib/source-history";

import { ActionModal, ConfirmOrderModal } from "../order-dialogs";

/** Loads beside the order, so the stock column names its locations at once. */
function useLocationNames() {
  return { locations: useQuery(referenceQueries.locations).data ?? [] };
}

export default createDocumentPage({
  queryKey: (id) => ["sales-orders", id],
  load: (id) => getSalesOrder(id),
  loadFailure: "Something went wrong.",
  refreshes: [["sales-orders"]],
  useRelated: useLocationNames,
  Loading: () => <PageLoading label="Loading sales order…" />,
  Missing: ({ error }) => (
    <DocumentUnavailable
      heading="Sales order"
      notice={<ErrorNotice title="Could not load the sales order" error={error} />}
      back={{ href: "/orders", label: "Back to orders" }}
    />
  ),
  Page: SalesOrderDetail,
});

function SalesOrderDetail({
  data: order, visible, related: { locations }, user, store, refresh,
}: DocumentPageProps<SalesOrder, ReturnType<typeof useLocationNames>>) {
  const [dialog, setDialog] = useState<"confirm" | "deposit" | "invoice" | "cancel" | null>(null);
  const [amount, setAmount] = useState("");
  const [tender, setTender] = useState<"cash" | "eft">("eft");

  if (!visible) return null;

  const actions = salesOrderActions(order, user);
  const money = (value: string) => formatSourceAmount(value, order);
  const status = SALES_ORDER_STATUS[order.status];
  const locationName = (locationId: string | null) =>
    locationId === order.location_id && order.location_name
      ? order.location_name
      : locations.find((location) => location.id === locationId)?.name ?? "another location";
  const done = async (updated: SalesOrder) => {
    store(() => updated);
    setDialog(null);
    await refresh();
  };
  const problem = depositProblem(amount, order.balance);
  const remaining = remainingOnOrder(order);
  const unheldLines = order.lines.filter((line) => line.held_qty < line.qty).length;
  const hasDeposits = Number(order.amount_paid) > 0;

  return (
    <Stack gap={6} className="firstout-shrink-stack">
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-heading-05">
            {order.so_number} <Tag type={status.tag}>{status.label}</Tag>
            {order.is_archive && <Tag type="warm-gray">Imported history</Tag>}
          </h1>
          <p className="cds--type-body-01">
            {order.customer_name} · created {formatDate(order.created_at)}
            {order.location_name ? ` · ${order.location_name}` : ""}
            {order.quote_id && <> · <a className="cds--link" href={`/quotes/${order.quote_id}`}>From quote</a></>}
          </p>
        </div>
        <div className="firstout-catalogue-actions">
          {actions.cancel && <Button kind="danger--ghost" onClick={() => setDialog("cancel")}>Cancel order</Button>}
          {actions.confirm && <Button onClick={() => setDialog("confirm")}>Confirm order</Button>}
          {actions.addDeposit && (
            <Button kind="secondary" onClick={() => { setAmount(""); setTender("eft"); setDialog("deposit"); }}>
              Add deposit
            </Button>
          )}
          {actions.invoice && <Button onClick={() => setDialog("invoice")}>Invoice</Button>}
          {order.invoice_id && (
            <Button kind="tertiary" href={`/invoices/${order.invoice_id}`}>{invoiceLinkLabel(order)}</Button>
          )}
        </div>
      </div>

      {order.awaiting_stock && (
        <DocumentNotice
          kind="warning"
          title="Awaiting stock"
          subtitle={`${plural(unheldLines, "line")} could not be held at ${order.location_name ?? "the order's location"}. Complete any kit picks. Receive or transfer the remaining stock there before invoicing.`}
        />
      )}
      {order.status === "invoiced" && order.invoice_id && (
        <DocumentNotice kind="info" title="Invoiced"
          subtitle={`${hasDeposits ? `The ${money(order.amount_paid)} in deposits was applied to the tax invoice. ` : ""}Anything still owed is collected on the invoice, not here.`} />
      )}
      {actions.storefront && (
        <DocumentNotice kind="info" title="Storefront order"
          subtitle={`Refunds and cancellation go through the storefront refund flow under Storefront handoffs on the orders list.${actions.invoiceBlockedByHandoff ? ` ${actions.invoiceBlockedByHandoff}` : ""}`} />
      )}
      {actions.invoiceNeedsLocation && (
        <DocumentNotice kind="warning" title="This order can't be invoiced"
          subtitle="It has no location to issue the unheld stock from, and an open order's location can't be set. Cancel it, then accept the quote or confirm the order again with a location." />
      )}
      {order.status === "draft" && (
        <DocumentNotice kind="info" title="Draft order"
          subtitle="Confirm it to choose the location and hold stock. Deposits and the invoice come after." />
      )}

      <dl className="firstout-sale-summary">
        <SummaryRow label="Subtotal excl. VAT">{money(order.subtotal_ex_vat)}</SummaryRow>
        <SummaryRow label="VAT">{money(order.vat_amount)}</SummaryRow>
        <SummaryRow label="Total incl. VAT" total>{money(order.total_inc_vat)}</SummaryRow>
        <SummaryRow label={order.status === "invoiced" ? "Deposits taken" : "Paid to date"}>{money(order.amount_paid)}</SummaryRow>
        {remaining !== null && <SummaryRow label="Remaining">{money(remaining)}</SummaryRow>}
        {order.status === "invoiced" && order.invoice_id && (
          // The API's balance still reports the remainder; it is owed on the tax invoice now.
          <SummaryRow label="Still owed">
            <a className="cds--link" href={`/invoices/${order.invoice_id}`}>See the invoice</a>
          </SummaryRow>
        )}
      </dl>

      <section aria-labelledby="order-lines-heading">
        <h2 id="order-lines-heading" className="cds--type-heading-03">Lines</h2>
        <DocumentTable
          table={{ size: "md", "aria-labelledby": "order-lines-heading" }}
          rows={order.lines}
          rowKey={(line) => line.id}
          columns={[
            {
              header: "Product",
              cell: (line) => (
                <>
                  {line.description}{" "}
                  <SkuLink id={line.sku_id} context={{ ids: order.lines.map((item) => item.sku_id), label: order.so_number }}>
                    {line.our_ref}
                  </SkuLink>
                  {line.price_warning && <div className="cds--type-helper-text-01">{line.price_warning}</div>}
                </>
              ),
            },
            { header: "Qty", cell: (line) => line.qty },
            { header: "Unit excl. VAT", cell: (line) => money(line.unit_ex_vat) },
            {
              header: "Discount",
              cell: (line) => line.discount_percent && Number(line.discount_percent) > 0 ? `${line.discount_percent}%` : "—",
            },
            { header: "Stock", cell: (line) => <StockCell stock={lineStock(order, line)} locationName={locationName} /> },
          ]}
        />
      </section>

      <section aria-labelledby="order-deposits-heading">
        <h2 id="order-deposits-heading" className="cds--type-heading-03">Deposits</h2>
        {order.payments.length === 0 ? (
          <p className="cds--type-body-01">
            {actions.storefront && hasDeposits ? `Paid on the storefront (${money(order.amount_paid)}).` : "No deposits yet."}
          </p>
        ) : (
          <DocumentTable
            table={{ size: "sm", "aria-labelledby": "order-deposits-heading" }}
            rows={order.payments}
            rowKey={(payment) => payment.id}
            columns={[
              { header: "Date", cell: (payment) => formatDate(payment.paid_on) },
              { header: "Tender", cell: (payment) => (payment.tender === "eft" ? "EFT" : "Cash") },
              { header: "Amount", cell: (payment) => money(payment.amount) },
            ]}
          />
        )}
      </section>

      {order.notes && <p className="cds--type-body-01">Note: {order.notes}</p>}

      <ConfirmOrderModal order={dialog === "confirm" ? order : null} onClose={() => setDialog(null)} onConfirmed={done} />

      <ActionModal
        open={dialog === "deposit"}
        heading={`Add deposit to ${order.so_number}`}
        primaryText="Add deposit"
        primaryDisabled={problem !== null}
        onClose={() => setDialog(null)}
        onSubmit={async () => done(await addSalesOrderPayment(order.id, { amount: amount.trim(), tender }))}
      >
        <TextInput
          id="order-deposit-amount"
          labelText="Amount (R)"
          inputMode="decimal"
          value={amount}
          onChange={(event) => setAmount(event.target.value)}
          invalid={amount !== "" && problem !== null}
          invalidText={problem ?? ""}
          helperText={`Remaining on this order: ${money(order.balance)}. Recorded today.`}
        />
        <Select id="order-deposit-tender" labelText="Paid by" value={tender}
          onChange={(event) => setTender(event.target.value === "cash" ? "cash" : "eft")}>
          <SelectItem value="eft" text="EFT" />
          <SelectItem value="cash" text="Cash" />
        </Select>
      </ActionModal>

      <ActionModal
        open={dialog === "invoice"}
        heading={`Invoice ${order.so_number}?`}
        primaryText="Issue tax invoice"
        onClose={() => setDialog(null)}
        onSubmit={async () => done(await remainderInvoiceSalesOrder(order.id))}
      >
        <p>
          Issues a tax invoice for the full order ({money(order.total_inc_vat)})
          {hasDeposits ? `, applies the ${money(order.amount_paid)} paid in deposits` : ""} and leaves{" "}
          {money(order.balance)} owing on it.
          {unheldLines > 0 && ` ${plural(unheldLines, "unheld line")} will be issued. Kits with picks use their confirmed stock location. Other stock comes from ${order.location_name ?? "the order's location"}.`}
        </p>
      </ActionModal>

      <ActionModal
        open={dialog === "cancel"}
        danger
        heading={`Cancel ${order.so_number}?`}
        primaryText="Cancel order"
        secondaryText="Keep order"
        onClose={() => setDialog(null)}
        onSubmit={async () => done(await cancelSalesOrder(order.id))}
      >
        <p>Held stock goes back on the shelf. This can&apos;t be undone.</p>
        {hasDeposits && (
          <p>
            The {money(order.amount_paid)} in deposits is booked as refunded, but nothing is paid out:
            pay it back to the customer yourself.
          </p>
        )}
      </ActionModal>
    </Stack>
  );
}

function StockCell({ stock, locationName }: {
  stock: ReturnType<typeof lineStock>;
  locationName: (locationId: string | null) => string;
}) {
  switch (stock.kind) {
    case "issued":
      return <>Issued{stock.locationId ? ` from ${locationName(stock.locationId)}` : ""}</>;
    case "held":
      return <Tag size="sm" type="green">Held at {locationName(stock.locationId)}</Tag>;
    case "awaiting":
      return <Tag size="sm" type="magenta">Awaiting stock</Tag>;
    case "not_held":
      return <Tag size="sm" type="gray">Not held</Tag>;
    default:
      return <>—</>;
  }
}
