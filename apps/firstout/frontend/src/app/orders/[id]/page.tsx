"use client";

import {
  Button,
  InlineNotification,
  Select,
  SelectItem,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tag,
  TextInput,
} from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useParams } from "next/navigation";
import { useState } from "react";

import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import { SkuLink } from "@/components/sku-link";
import {
  addSalesOrderPayment,
  cancelSalesOrder,
  getSalesOrder,
  remainderInvoiceSalesOrder,
  type SalesOrder,
  type SalesOrderStatus,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { depositProblem, invoiceLinkLabel, remainingOnOrder, salesOrderActions } from "@/lib/sales-order-state";
import { formatSourceAmount } from "@/lib/source-history";

import { ActionModal, ConfirmOrderModal } from "../order-dialogs";

const STATUS: Record<SalesOrderStatus, { label: string; tag: "gray" | "blue" | "magenta" | "green" | "red" }> = {
  draft: { label: "Draft", tag: "gray" },
  open: { label: "Open", tag: "blue" },
  awaiting_stock: { label: "Awaiting stock", tag: "magenta" },
  invoiced: { label: "Invoiced", tag: "green" },
  cancelled: { label: "Cancelled", tag: "red" },
};

export default function SalesOrderPage() {
  const { id } = useParams<{ id: string }>();
  const { user } = useAuth();
  const client = useQueryClient();
  const query = useQuery({ queryKey: ["sales-orders", id], queryFn: () => getSalesOrder(id), enabled: Boolean(user) });
  const locations = useQuery(referenceQueries.locations).data ?? [];
  const [dialog, setDialog] = useState<"confirm" | "deposit" | "invoice" | "cancel" | null>(null);
  const [amount, setAmount] = useState("");
  const [tender, setTender] = useState<"cash" | "eft">("eft");

  if (query.error) {
    return (
      <Stack gap={5}>
        <h1 className="cds--type-heading-05">Sales order</h1>
        <ErrorNotice title="Could not load the sales order" error={query.error.message || "Something went wrong."} />
        <div><Button kind="tertiary" href="/orders">Back to orders</Button></div>
      </Stack>
    );
  }
  const order = query.data;
  if (!order) return <PageLoading label="Loading sales order…" />;

  const actions = salesOrderActions(order, user);
  const money = (value: string) => formatSourceAmount(value, order);
  const status = STATUS[order.status];
  const locationName = (locationId: string | null) =>
    locationId === order.location_id && order.location_name
      ? order.location_name
      : locations.find((location) => location.id === locationId)?.name ?? "another location";
  const done = async (updated: SalesOrder) => {
    client.setQueryData(["sales-orders", id], updated);
    setDialog(null);
    await client.invalidateQueries({ queryKey: ["sales-orders"], exact: false });
  };
  const problem = depositProblem(amount, order.balance);
  const remaining = remainingOnOrder(order);
  const unheldLines = order.lines.filter((line) => line.held_qty < line.qty).length;

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-heading-05">
            {order.so_number} <Tag type={status.tag}>{status.label}</Tag>
            {order.is_archive && <Tag type="warm-gray">Imported history</Tag>}
          </h1>
          <p className="cds--type-body-01">
            {order.customer_name} · created {order.created_at.slice(0, 10)}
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
        <InlineNotification
          kind="warning"
          lowContrast
          hideCloseButton
          title="Awaiting stock"
          subtitle={`${unheldLines} line${unheldLines === 1 ? "" : "s"} could not be held at ${order.location_name ?? "the order's location"}. Receive or transfer stock there before invoicing; the invoice issues those lines from it.`}
        />
      )}
      {order.status === "invoiced" && (
        <InlineNotification kind="info" lowContrast hideCloseButton title="Invoiced"
          subtitle={`The ${money(order.amount_paid)} in deposits was applied to the tax invoice. Anything still owed is collected on the invoice, not here.`} />
      )}
      {order.status === "draft" && (
        <InlineNotification kind="info" lowContrast hideCloseButton title="Draft order"
          subtitle="Confirm it to choose the location and hold stock. Deposits and the invoice come after." />
      )}

      <dl className="firstout-sale-summary">
        <div className="firstout-sale-summary__row"><dt>Subtotal excl. VAT</dt><dd>{money(order.subtotal_ex_vat)}</dd></div>
        <div className="firstout-sale-summary__row"><dt>VAT</dt><dd>{money(order.vat_amount)}</dd></div>
        <div className="firstout-sale-summary__row firstout-sale-summary__row--total">
          <dt>Total incl. VAT</dt><dd>{money(order.total_inc_vat)}</dd>
        </div>
        <div className="firstout-sale-summary__row">
          <dt>{order.status === "invoiced" ? "Deposits taken" : "Paid to date"}</dt><dd>{money(order.amount_paid)}</dd>
        </div>
        {remaining !== null && (
          <div className="firstout-sale-summary__row"><dt>Remaining</dt><dd>{money(remaining)}</dd></div>
        )}
        {order.status === "invoiced" && order.invoice_id && (
          // The API's balance still reports the remainder; it is owed on the tax invoice now.
          <div className="firstout-sale-summary__row">
            <dt>Still owed</dt>
            <dd><a className="cds--link" href={`/invoices/${order.invoice_id}`}>See the invoice</a></dd>
          </div>
        )}
      </dl>

      <section aria-labelledby="order-lines-heading">
        <h2 id="order-lines-heading" className="cds--type-heading-03">Lines</h2>
        <Table size="md" aria-labelledby="order-lines-heading">
          <TableHead>
            <TableRow>
              <TableHeader>Product</TableHeader>
              <TableHeader>Qty</TableHeader>
              <TableHeader>Unit excl. VAT</TableHeader>
              <TableHeader>Discount</TableHeader>
              <TableHeader>Stock</TableHeader>
            </TableRow>
          </TableHead>
          <TableBody>
            {order.lines.map((line) => (
              <TableRow key={line.id}>
                <TableCell>
                  {line.description}{" "}
                  <SkuLink id={line.sku_id} context={{ ids: order.lines.map((item) => item.sku_id), label: order.so_number }}>
                    {line.our_ref}
                  </SkuLink>
                  {line.price_warning && <div className="cds--type-helper-text-01">{line.price_warning}</div>}
                </TableCell>
                <TableCell>{line.qty}</TableCell>
                <TableCell>{money(line.unit_ex_vat)}</TableCell>
                <TableCell>{line.discount_percent && Number(line.discount_percent) > 0 ? `${line.discount_percent}%` : "—"}</TableCell>
                <TableCell>
                  {line.held_qty >= line.qty ? (
                    <Tag size="sm" type="green">Held at {locationName(line.hold_location_id)}</Tag>
                  ) : order.status === "invoiced" || order.status === "cancelled" ? (
                    "—"
                  ) : order.awaiting_stock ? (
                    <Tag size="sm" type="magenta">Awaiting stock</Tag>
                  ) : (
                    <Tag size="sm" type="gray">Not held</Tag>
                  )}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </section>

      <section aria-labelledby="order-deposits-heading">
        <h2 id="order-deposits-heading" className="cds--type-heading-03">Deposits</h2>
        {order.payments.length === 0 ? (
          <p className="cds--type-body-01">No deposits yet.</p>
        ) : (
          <Table size="sm" aria-labelledby="order-deposits-heading">
            <TableHead>
              <TableRow><TableHeader>Date</TableHeader><TableHeader>Tender</TableHeader><TableHeader>Amount</TableHeader></TableRow>
            </TableHead>
            <TableBody>
              {order.payments.map((payment) => (
                <TableRow key={payment.id}>
                  <TableCell>{payment.paid_on}</TableCell>
                  <TableCell>{payment.tender === "eft" ? "EFT" : "Cash"}</TableCell>
                  <TableCell>{money(payment.amount)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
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
          Issues a tax invoice for the full order ({money(order.total_inc_vat)}), applies the{" "}
          {money(order.amount_paid)} paid in deposits and leaves {money(order.balance)} owing.
          {unheldLines > 0 && ` ${unheldLines} unheld line${unheldLines === 1 ? "" : "s"} will be issued from ${order.location_name ?? "the order's location"}.`}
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
        <p>
          Held stock goes back on the shelf
          {Number(order.amount_paid) > 0 ? ` and the ${money(order.amount_paid)} in deposits is booked as refunded` : ""}.
          This can&apos;t be undone.
        </p>
      </ActionModal>
    </Stack>
  );
}
