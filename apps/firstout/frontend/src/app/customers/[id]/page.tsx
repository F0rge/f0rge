"use client";

import { currentForWrite } from "@/lib/query-client";
import { LoadingRegion } from "@/components/page-loading";
import { Button, InlineNotification, SkeletonText, Stack, Tag, Tile } from "@carbon/react";
import { useParams, useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { CustomerPortalAccessPanel } from "@/components/customer-portal-access";
import { CustomerCrmBadges } from "@/components/customer-crm-badges";
import { PartyHistoryLoading, SalesHistoryTable } from "@/components/records/history-tables";
import { PartyRecords, PartyRecordsLoading } from "@/components/records/party-records";
import { PartyArchiveAction } from "@/components/party-archive-actions";
import {
  CustomerFormFields,
  RepriceDraftsModal,
  formFromCustomer,
} from "@/components/customer-form-fields";
import {
  canManageCustomerCredit,
  canMutateCustomers,
  customerInvoicesHref,
  formatZarAmount,
  getCustomer,
  repriceCustomerDrafts,
  setCustomerArchived,
  updateCustomer,
  type CreateCustomerPayload,
  type CustomerCrm,
  type PriceListOption,
} from "@/lib/api";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { queryKeys, referenceQueries } from "@/lib/queries";
import { formatIsoDate } from "@/lib/customer-crm";
import { isCin7GeneratedPriceList } from "@/lib/price-lists";

function DetailRow({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <div className="cds--label">{label}</div>
      <p className="cds--type-body-01 firstout-break-text">{value || "—"}</p>
    </div>
  );
}

function priceListLabel(customer: CustomerCrm, priceLists: PriceListOption[]): string {
  if (!customer.price_list_id) {
    return "—";
  }
  const name =
    priceLists.find((entry) => entry.id === customer.price_list_id)?.name ??
    customer.price_list_id;
  return isCin7GeneratedPriceList(name) ? `${name} · classification sets the price` : name;
}

export default function CustomerDetailPage() {
  const params = useParams<{ id: string }>();
  return <CustomerDetail key={params.id} id={params.id} />;
}

function CustomerDetail({ id }: { id: string }) {
  const router = useRouter();
  const { user } = useAuth();
  const canMutate = canMutateCustomers(user);
  const canEditCredit = canManageCustomerCredit(user);
  const client = useQueryClient();
  const detailKey = [...queryKeys.customers, "detail", id];
  const detail = useQuery({
    queryKey: detailKey,
    queryFn: () => getCustomer(id),
    enabled: Boolean(user && id),
  });
  const customer = detail.data;
  const current = currentForWrite(detail);
  const priceLists = useQuery(referenceQueries.priceLists);
  const { error, setError } = usePageError(detail.error ?? priceLists.error, "Failed to load customer.");
  // Only the fields changed here, so a refresh never replaces what someone is typing.
  const [edits, setEdits] = useState<Partial<CreateCustomerPayload>>({});
  const [saving, setSaving] = useState(false);
  const [success, setSuccess] = useState<string | null>(null);
  const [repriceOpen, setRepriceOpen] = useState(false);
  // Only the update response carries these counts, so they are kept apart from the customer.
  const [drafts, setDrafts] = useState({ quotes: 0, orders: 0 });
  const [repriceBusy, setRepriceBusy] = useState(false);

  function saved(updated: CustomerCrm) {
    client.setQueryData(detailKey, updated);
    setEdits({});
    // Also restarts a load still in flight from before this change, which would undo it.
    void client.invalidateQueries({ queryKey: queryKeys.customers });
  }

  async function handleSave() {
    if (!customer || !current || !canMutate || customer.is_archived || !Object.keys(edits).length) {
      return;
    }
    const form = { ...formFromCustomer(customer), ...edits };
    if (!form.name.trim()) {
      setError("Customer name is required.");
      return;
    }
    setSaving(true);
    setError(null);
    setSuccess(null);
    try {
      const previous = customer.price_classification;
      const patch = { ...edits };
      if ("payment_terms_days" in patch) patch.payment_terms_days ??= null;
      if (!canEditCredit) {
        delete patch.credit_limit;
        delete patch.on_hold;
        delete patch.on_hold_reason;
      }
      const updated = await updateCustomer(customer.id, patch);
      saved(updated);
      const counts = { quotes: updated.draft_quote_count ?? 0, orders: updated.draft_sales_order_count ?? 0 };
      if (previous !== updated.price_classification && counts.quotes + counts.orders > 0) {
        setDrafts(counts);
        setRepriceOpen(true);
        setSuccess("Classification saved. Confirm whether to reprice drafts.");
      } else {
        setSuccess("Customer updated.");
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to update customer.");
    } finally {
      setSaving(false);
    }
  }

  async function confirmReprice() {
    if (!customer || !current) {
      return;
    }
    setRepriceBusy(true);
    setError(null);
    try {
      const result = await repriceCustomerDrafts(customer.id);
      setRepriceOpen(false);
      setSuccess(
        `Repriced ${result.quotes} draft quotes and ${result.sales_orders} draft sales orders. Issued invoices were left unchanged.`,
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not reprice drafts.");
    } finally {
      setRepriceBusy(false);
    }
  }

  if (detail.isPending || priceLists.isPending) {
    return (
      <Stack gap={6} className="firstout-loading-motion">
        <div>
          <Button kind="ghost" size="sm" onClick={() => router.push("/customers")}>Back to customers</Button>
          <SkeletonText heading width="min(22rem, 85%)" />
        </div>
        <LoadingRegion label="Loading customer…">
          <Stack gap={6}>
            <Tile>
              <Stack gap={5}>
                <h2 className="cds--type-productive-heading-03">Account</h2>
                <div className="firstout-detail-grid">
                  {[
                    "Classification", "Open invoices", "Overdue", "Active laybys", "Last purchase",
                    "Price list", "Phone", "Email", "VAT number", "Billing address",
                    ...(canEditCredit ? ["Credit limit"] : []),
                  ].map((label) => (
                    <div key={label}>
                      <div className="cds--label">{label}</div>
                      <SkeletonText width="65%" />
                    </div>
                  ))}
                </div>
              </Stack>
            </Tile>
            <PartyRecordsLoading announce={false} />
            <PartyHistoryLoading type="sales" />
          </Stack>
        </LoadingRegion>
      </Stack>
    );
  }

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <Button kind="ghost" size="sm" onClick={() => router.push(`/customers${customer?.is_archived ? "?archived=true" : ""}`)}>
            Back to customers
          </Button>
          <h1 className="cds--type-productive-heading-04">{customer?.name ?? "Customer"}</h1>
          {customer?.is_archived ? <Tag type="gray">Archived</Tag> : null}
          {customer ? <CustomerCrmBadges customer={customer} /> : null}
        </div>
        {customer ? (
          <div className="firstout-catalogue-actions">
            {canMutate ? <PartyArchiveAction
              key={customer.id}
              kind="customer"
              name={customer.name}
              archived={customer.is_archived}
              disabled={saving || repriceBusy || !current}
              onConfirm={async () => {
                if (!current) return;
                const updated = await setCustomerArchived(customer.id, !customer.is_archived);
                saved(updated);
                setRepriceOpen(false);
                setSuccess(updated.is_archived ? "Customer archived. Account details and history are preserved." : "Customer restored to the active list.");
              }}
            /> : null}
            <Button
              kind="tertiary"
              onClick={() => router.push(customerInvoicesHref(customer.name))}
            >
              View invoices
            </Button>
            <Button kind="tertiary" onClick={() => router.push(`/laybys?customer=${customer.id}`)}>
              View laybys
            </Button>
          </div>
        ) : null}
      </div>

      {error ? (
        <InlineNotification
          kind="error"
          title="Error"
          subtitle={error}
          onCloseButtonClick={() => setError(null)}
          lowContrast
        />
      ) : null}

      {success ? (
        <InlineNotification
          kind="success"
          title="Saved"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
          lowContrast
        />
      ) : null}

      {customer?.is_archived ? <InlineNotification kind="info" title="This customer is archived" subtitle="Contacts, terms and available history are preserved. Restore the account before using it in new transactions." hideCloseButton lowContrast /> : null}

      {customer ? (
        <>
          <Tile>
            <Stack gap={5}>
              <h2 className="cds--type-productive-heading-03">Account</h2>
              <div className="firstout-detail-grid">
                <DetailRow
                  label="Classification"
                  value={
                    customer.price_classification === "Retail"
                      ? "Retail · incl. VAT"
                      : `${customer.price_classification} · excl. VAT`
                  }
                />
                <DetailRow label="Open invoices" value={formatZarAmount(customer.open_invoices_zar)} />
                <DetailRow
                  label="Overdue"
                  value={
                    customer.overdue_invoices_count > 0
                      ? `${customer.overdue_invoices_count} · ${formatZarAmount(customer.overdue_invoices_zar)}`
                      : "—"
                  }
                />
                <DetailRow
                  label="Active laybys"
                  value={
                    customer.active_laybys_count > 0
                      ? formatZarAmount(customer.active_laybys_zar)
                      : "—"
                  }
                />
                <DetailRow label="Last purchase" value={formatIsoDate(customer.last_purchase_date)} />
                <DetailRow label="Price list" value={priceListLabel(customer, priceLists.data ?? [])} />
                <DetailRow label="Phone" value={customer.phone ?? "—"} />
                <DetailRow label="Email" value={customer.email ?? "—"} />
                <DetailRow label="VAT number" value={customer.vat_number ?? "—"} />
                <DetailRow label="Billing address" value={customer.billing_address ?? "—"} />
                {canEditCredit ? (
                  <DetailRow
                    label="Credit limit"
                    value={customer.credit_limit ? formatZarAmount(customer.credit_limit) : "—"}
                  />
                ) : null}
              </div>
            </Stack>
          </Tile>

          {canMutate && !customer.is_archived && customer.customer_type === "trade" ? (
            <CustomerPortalAccessPanel key={customer.id} customerId={customer.id} defaultEmail={customer.email ?? ""} />
          ) : null}

          {canMutate && !customer.is_archived ? (
            <Tile>
              <Stack gap={5}>
                <h2 className="cds--type-productive-heading-03">Edit profile</h2>
                <CustomerFormFields
                  idPrefix="detail-customer"
                  form={{ ...formFromCustomer(customer), ...edits }}
                  onChange={(patch) => setEdits((current) => {
                    const next = { ...current, ...patch };
                    const original = formFromCustomer(customer);
                    for (const field of Object.keys(patch) as (keyof CreateCustomerPayload)[]) {
                      if (patch[field] === original[field]) delete next[field];
                    }
                    return next;
                  })}
                  showCreditFields={canEditCredit}
                />
                <Button
                  kind="primary"
                  disabled={saving || !current || !Object.keys(edits).length || !(edits.name ?? customer.name).trim()}
                  onClick={() => void handleSave()}
                >
                  Save
                </Button>
              </Stack>
            </Tile>
          ) : null}
          <PartyRecords kind="customers" id={customer.id} />
          <SalesHistoryTable customerId={customer.id} />
        </>
      ) : (
        <InlineNotification
          kind="error"
          title="Not found"
          subtitle="This customer could not be loaded."
          hideCloseButton
          lowContrast
        />
      )}
      <RepriceDraftsModal
        open={repriceOpen}
        quotes={drafts.quotes}
        orders={drafts.orders}
        busy={repriceBusy || !current}
        onConfirm={() => void confirmReprice()}
        onCancel={() => {
          setRepriceOpen(false);
          setSuccess("Classification saved. Draft quotes and orders kept their prices.");
        }}
      />
    </Stack>
  );
}
