"use client";

import { currentForWrite } from "@/lib/query-client";
import { referenceQueries } from "@/lib/queries";
import Link from "next/link";
import {
  Button,
  FileUploaderDropContainer,
  FileUploaderItem,
  InlineNotification,
  NumberInput,
  Select,
  SelectItem,
  Stack,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useState } from "react";

import { PageLoading } from "@/components/page-loading";
import {
  canMutateBooks,
  createBill,
  getBill,
  getPurchaseOrder,
  listBillAccounts,
  updateBill,
  uploadBillAttachment,
  type BillApprovalStatus,
} from "@/lib/api";
import { useBooksDraftNavigation } from "@/hooks/use-books-draft-navigation";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { billLineAmount, billLineVat, billTotals, type BillLineInput } from "@/lib/bill-totals";
import { addIsoDays, localIsoDate } from "@/lib/dates";
import { formatCurrencyAmount, formatZarAmount, vatPercentLabel } from "@/lib/money";
import { queryWorkspace } from "@/lib/record-workspace-api";

type LineForm = BillLineInput & { description: string; account_code: string; vat: "none" | "standard" };

const amountCell = { textAlign: "right", fontVariantNumeric: "tabular-nums" } as const;

const emptyLine = (): LineForm => ({ description: "", qty: 1, unit_amount: "", account_code: "1300", vat: "none" });

function emptyBillFields(purchaseOrderId = "") {
  const issueDate = localIsoDate();
  return {
    supplierId: "",
    supplierRef: "",
    issueDate,
    dueDate: addIsoDays(issueDate, 30),
    currency: "ZAR",
    fxToZar: "",
    notes: "",
    purchaseOrderId,
    lines: [emptyLine()],
  };
}

type BillFields = ReturnType<typeof emptyBillFields>;

function billDraftSnapshot(fields: BillFields) {
  const lines = fields.lines.filter((line) =>
    line.description || line.qty !== 1 || line.unit_amount || line.account_code !== "1300" || line.vat !== "none",
  );
  return JSON.stringify({ ...fields, lines });
}

function formatLineAmount(amount: number | null, currency: string): string {
  return amount === null ? "—" : formatCurrencyAmount(amount, currency);
}

export default function NewBillPage() {
  return (
    <Suspense fallback={<PageLoading label="Loading bill form…" kind="status" />}>
      <NewBill />
    </Suspense>
  );
}

function NewBill() {
  const searchParams = useSearchParams();
  return <BillEditor key={searchParams.toString()} searchParams={searchParams} />;
}

function BillEditor({ searchParams }: { searchParams: URLSearchParams }) {
  const router = useRouter();
  const duplicateOf = searchParams.get("from");
  // A bill not yet approved reopens in this form; approval locks what it posts.
  const editing = searchParams.get("edit");
  const sourceId = editing ?? duplicateOf;
  // From a purchase order's landing invoice: ?po=<id>&landing=factory|freight|clearance.
  const fromPo = searchParams.get("po");
  const landingKind = searchParams.get("landing");
  const { user } = useAuth();
  const canMutate = canMutateBooks(user);
  const suppliersQuery = useQuery({ ...referenceQueries.suppliers, enabled: Boolean(user) });
  const suppliers = suppliersQuery.data ?? [];
  const accountsQuery = useQuery({ queryKey: ["bills", "accounts"], queryFn: listBillAccounts, enabled: Boolean(user) });
  const settingsQuery = useQuery({ ...referenceQueries.settings, enabled: Boolean(user) });
  const vatRate = settingsQuery.data?.vat_rate ?? "0.15";
  const [blank] = useState(() => emptyBillFields(fromPo ?? ""));
  const [{ fields, initial }, setDraft] = useState({ fields: blank, initial: blank });
  const { supplierId, supplierRef, issueDate, dueDate, currency, fxToZar, notes, purchaseOrderId, lines } = fields;
  const [dueTouched, setDueTouched] = useState(false);
  // A landing invoice or the edited draft may link to another supplier's order.
  const [openedOrderId, setOpenedOrderId] = useState(fromPo ?? "");

  function patchFields(patch: Partial<BillFields>) {
    setDraft((current) => ({ ...current, fields: { ...current.fields, ...patch } }));
  }
  const [sourcePending, setSourcePending] = useState(Boolean(sourceId));
  const [files, setFiles] = useState<File[]>([]);
  const [saving, setSaving] = useState(false);
  const { error, setError } = usePageError(suppliersQuery.error, "Failed to load suppliers.");
  const [savedId, setSavedId] = useState<string | null>(null);
  const guard = useBooksDraftNavigation(
    !savedId && (files.length > 0 || billDraftSnapshot(fields) !== billDraftSnapshot(initial)),
    saving,
  );
  const ordersQuery = useQuery({
    queryKey: ["purchase-orders", "for-bill", supplierId],
    queryFn: () =>
      queryWorkspace<{ id: string; po_number: string }>("purchase-orders", {
        q: "",
        lifecycle: "all",
        match: "all",
        filters: [{ field: "supplier_id", operator: "eq", value: supplierId }],
        sort: { field: "po_number", direction: "desc" },
        limit: 100,
        offset: 0,
      }),
    enabled: Boolean(user && supplierId),
  });
  const openedOrderQuery = useQuery({
    queryKey: ["purchase-orders", "detail", openedOrderId],
    queryFn: () => getPurchaseOrder(openedOrderId),
    enabled: Boolean(user && openedOrderId),
  });
  const openedOrder = openedOrderQuery.data;
  const landingOrder = fromPo && openedOrder?.id === fromPo ? openedOrder : undefined;
  const orders = ordersQuery.data?.items ?? [];

  // Fills the form once, so it stays a plain load: a cached copy that refreshed would overwrite edits.
  useEffect(() => {
    if (!user || !sourceId) return;
    let cancelled = false;
    getBill(sourceId)
      .then((source) => {
        if (cancelled) return;
        if (editing && source.approval_status === "approved") {
          setError("This bill is approved, so only its due date and notes can change. Change them on the bill.");
          return;
        }
        // A duplicate copies the supplier and lines. Its dates, reference and rate are new.
        const loaded = {
          ...blank,
          supplierId: source.supplier_id,
          currency: source.currency,
          notes: source.notes ?? "",
          lines: source.lines.map((line): LineForm => ({
            description: line.description,
            qty: Number(line.qty),
            unit_amount: line.unit_amount,
            account_code: line.account_code,
            vat: line.vat_rate === null ? "none" : "standard",
          })),
        };
        if (editing) {
          loaded.supplierRef = source.supplier_ref;
          loaded.issueDate = source.issue_date;
          loaded.dueDate = source.due_date ?? "";
          loaded.fxToZar = source.currency !== "ZAR" ? source.fx_to_zar : "";
          loaded.purchaseOrderId = source.purchase_order_id ?? "";
          setDueTouched(true);
          setOpenedOrderId(loaded.purchaseOrderId);
        }
        setDraft((current) => current.fields === blank ? { fields: loaded, initial: loaded } : current);
      })
      .catch((err: unknown) => {
        if (!cancelled) setError(err instanceof Error ? err.message : "Failed to load the bill to copy.");
      })
      .finally(() => {
        if (!cancelled) setSourcePending(false);
      });
    return () => {
      cancelled = true;
    };
  }, [user, sourceId, editing, blank, setError]);

  // Fills the form from the landing invoice once, like a duplicate: a draft for the bookkeeper to check.
  useEffect(() => {
    if (!landingOrder || sourceId) return;
    const landing = landingOrder.bills.find((bill) => bill.kind === landingKind);
    if (!landing) return;
    const landed = landingOrder.landed_at ? localIsoDate(new Date(landingOrder.landed_at)) : blank.issueDate;
    const loaded: BillFields = {
      ...blank,
      supplierId: landing.kind === "factory" ? landingOrder.supplier_id : "",
      supplierRef: landing.invoice_number,
      currency: landing.currency,
      fxToZar: landing.currency !== "ZAR" ? landingOrder.fx_to_zar ?? "" : "",
      issueDate: landed,
      dueDate: addIsoDays(landed, 30),
      lines: [{
        ...emptyLine(),
        description: `${landing.kind[0].toUpperCase()}${landing.kind.slice(1)} invoice for ${landingOrder.po_number}`,
        unit_amount: landing.amount,
      }],
    };
    setDraft((current) => current.fields === blank ? { fields: loaded, initial: loaded } : current);
  }, [landingOrder, landingKind, sourceId, blank]);

  const foreign = currency.trim().toUpperCase() !== "ZAR";
  const code = currency.trim().toUpperCase() || "ZAR";
  const totals = billTotals(lines, foreign ? fxToZar : null, vatRate);
  const accounts = accountsQuery.data ?? [];
  const linesValid = lines.every(
    (line) => line.description.trim() && typeof line.qty === "number" && line.qty > 0 && Number(line.unit_amount) > 0,
  );
  const dueValid = !dueDate || dueDate >= issueDate;
  const formValid =
    currentForWrite(suppliersQuery) && !!supplierId && !!supplierRef.trim() && !!issueDate && dueValid && linesValid && (!foreign || Number(fxToZar) > 0);

  function chooseSupplier(id: string) {
    // Another supplier's own orders no longer apply, but a landing invoice's order still does.
    const supplier = suppliers.find((entry) => entry.id === id);
    patchFields({
      supplierId: id,
      purchaseOrderId: purchaseOrderId === openedOrderId ? purchaseOrderId : "",
      currency: supplier ? supplier.default_currency || "ZAR" : currency,
    });
  }

  function updateLine(index: number, patch: Partial<LineForm>) {
    patchFields({ lines: lines.map((line, i) => (i === index ? { ...line, ...patch } : line)) });
  }

  async function save(approval: BillApprovalStatus) {
    if (!formValid) return;
    setSaving(true);
    setError(null);
    const fields = {
      supplier_ref: supplierRef.trim(),
      issue_date: issueDate,
      currency: currency.trim(),
      fx_to_zar: foreign ? fxToZar.trim() : undefined,
      lines: lines.map((line) => ({
        description: line.description.trim(),
        qty: Number(line.qty),
        unit_amount: line.unit_amount.trim(),
        account_code: line.account_code,
        vat: line.vat,
      })),
      purchase_order_id: purchaseOrderId || null,
    };
    try {
      if (editing) {
        await updateBill(editing, { ...fields, due_date: dueDate || undefined, notes: notes.trim() || null });
        guard.leave(() => router.push(`/bills/${editing}`));
        return;
      }
      const bill = await createBill({
        ...fields,
        supplier_id: supplierId,
        due_date: dueDate || undefined,
        notes: notes.trim() || undefined,
        approval_status: approval,
      });
      const failed: string[] = [];
      for (const file of files) {
        try {
          await uploadBillAttachment(bill.id, file);
        } catch {
          failed.push(file.name);
        }
      }
      if (failed.length) {
        setSavedId(bill.id);
        setError(`${bill.bill_number} was saved, but these files did not upload: ${failed.join(", ")}. Add them from the bill.`);
        return;
      }
      guard.leave(() => router.push(`/bills/${bill.id}`));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save bill.");
    } finally {
      setSaving(false);
    }
  }

  if (user && !canMutate) {
    return (
      <InlineNotification
        kind="error"
        title="Not allowed"
        subtitle="Creating a bill needs books access."
        hideCloseButton
        lowContrast
      />
    );
  }

  if (sourcePending || (fromPo && landingKind && !sourceId && openedOrderQuery.isPending)) {
    return <PageLoading label="Loading bill form…" kind="status" />;
  }

  return (
    <Stack gap={6}>
      {guard.confirmation}
      <div>
        <h1 className="cds--type-productive-heading-04">{editing ? "Edit bill" : "Create bill"}</h1>
        <p className="cds--type-body-01">
          {editing
            ? "Correct the draft. Nothing is in the books until it is approved."
            : "Enter a supplier invoice. Approve it when it’s ready to pay."}
        </p>
      </div>

      {error ? (
        <InlineNotification
          kind="error"
          title={savedId ? "Some files did not upload" : "Could not save"}
          subtitle={error}
          onCloseButtonClick={() => setError(null)}
          lowContrast
        />
      ) : null}

      <Stack gap={5}>
        <p className="cds--type-productive-heading-02">Supplier and dates</p>
        <Select
          disabled={!currentForWrite(suppliersQuery) || Boolean(editing)}
          id="bill-supplier"
          labelText="Supplier"
          helperText={editing ? "To change the supplier, discard this draft and create a new bill." : undefined}
          value={supplierId}
          onChange={(event) => chooseSupplier(event.target.value)}
        >
          <SelectItem value="" text="Select a supplier" />
          {suppliers.map((supplier) => (
            <SelectItem key={supplier.id} value={supplier.id} text={supplier.name} />
          ))}
        </Select>
        <TextInput
          id="bill-supplier-ref"
          labelText="Supplier invoice reference"
          helperText="The number printed on their invoice."
          value={supplierRef}
          onChange={(event) => patchFields({ supplierRef: event.target.value })}
        />
        <TextInput
          id="bill-issue-date"
          labelText="Issue date"
          type="date"
          value={issueDate}
          onChange={(event) => {
            const value = event.target.value;
            patchFields({ issueDate: value, dueDate: !dueTouched && value ? addIsoDays(value, 30) : dueDate });
          }}
        />
        <TextInput
          id="bill-due-date"
          labelText="Due date"
          type="date"
          helperText="Defaults to 30 days after the issue date."
          value={dueDate}
          invalid={!dueValid}
          invalidText="The due date can't be before the issue date."
          onChange={(event) => {
            patchFields({ dueDate: event.target.value });
            setDueTouched(true);
          }}
        />
        <Select
          id="bill-purchase-order"
          labelText="Purchase order (optional)"
          helperText="Link the order this bill is for."
          disabled={!supplierId && !purchaseOrderId}
          value={purchaseOrderId}
          onChange={(event) => patchFields({ purchaseOrderId: event.target.value })}
        >
          <SelectItem value="" text="No purchase order" />
          {openedOrder && !orders.some((order) => order.id === openedOrder.id) ? (
            <SelectItem value={openedOrder.id} text={`${openedOrder.po_number} · ${openedOrder.supplier_name}`} />
          ) : null}
          {orders.map((order) => (
            <SelectItem key={order.id} value={order.id} text={order.po_number} />
          ))}
        </Select>
        <TextInput id="bill-currency" labelText="Currency" value={currency} onChange={(event) => patchFields({ currency: event.target.value })} />
        {foreign ? (
          <TextInput
            id="bill-fx"
            labelText={`FX rate, ${currency.trim().toUpperCase()} to ZAR (required)`}
            helperText="Use the rate on the issue date."
            invalid={Boolean(duplicateOf) && !fxToZar.trim()}
            invalidText="Enter the rate on this bill's issue date. A copied bill's rate is not carried over."
            value={fxToZar}
            onChange={(event) => patchFields({ fxToZar: event.target.value })}
          />
        ) : null}
      </Stack>

      <Stack gap={4}>
        <p className="cds--type-productive-heading-02">Lines</p>
        {/* Seven columns do not fit a phone: the lines scroll inside this box, not the page. */}
        <div style={{ overflowX: "auto" }}>
          <div style={{ display: "grid", gap: "1rem", minWidth: "46rem" }}>
            {lines.map((line, index) => (
              <div
                key={`line-${index}`}
                style={{
                  display: "grid",
                  gridTemplateColumns: "2fr 1.4fr 0.8fr 1fr 1fr 1fr auto",
                  gap: "0.5rem",
                  alignItems: "end",
                }}
              >
                <TextInput
                  id={`bill-line-desc-${index}`}
                  labelText="Description"
                  hideLabel={index > 0}
                  value={line.description}
                  onChange={(event) => updateLine(index, { description: event.target.value })}
                />
                <Select
                  id={`bill-line-account-${index}`}
                  labelText="Account"
                  hideLabel={index > 0}
                  value={line.account_code}
                  onChange={(event) => updateLine(index, { account_code: event.target.value })}
                >
                  {/* A saved line may name an account no longer offered (archived since): keep it visible. */}
                  {accounts.some((account) => account.code === line.account_code) ? null : (
                    <SelectItem value={line.account_code} text={line.account_code === "1300" ? "1300 Inventory" : line.account_code} />
                  )}
                  {accounts.map((account) => (
                    <SelectItem key={account.id} value={account.code} text={`${account.code} ${account.name}`} />
                  ))}
                </Select>
                <NumberInput
                  id={`bill-line-qty-${index}`}
                  label="Qty"
                  hideLabel={index > 0}
                  min={1}
                  value={line.qty}
                  onChange={(_, { value }) => updateLine(index, { qty: value === "" ? "" : Number(value) })}
                />
                <TextInput
                  id={`bill-line-unit-${index}`}
                  labelText="Unit amount"
                  hideLabel={index > 0}
                  value={line.unit_amount}
                  onChange={(event) => updateLine(index, { unit_amount: event.target.value })}
                />
                <Select
                  id={`bill-line-vat-${index}`}
                  labelText="VAT"
                  hideLabel={index > 0}
                  value={line.vat}
                  onChange={(event) => updateLine(index, { vat: event.target.value === "standard" ? "standard" : "none" })}
                >
                  <SelectItem value="none" text="No VAT" />
                  <SelectItem value="standard" text={vatPercentLabel(vatRate)} />
                </Select>
                <div>
                  {index === 0 ? <p className="cds--label" style={amountCell}>Amount</p> : null}
                  <p className="cds--type-body-01" style={{ ...amountCell, lineHeight: "2.5rem" }}>
                    {formatLineAmount(billLineAmount(line), code)}
                  </p>
                  {billLineVat(line, vatRate) ? (
                    <p className="cds--helper-text-01" style={amountCell}>
                      + VAT {formatCurrencyAmount(billLineVat(line, vatRate), code)}
                    </p>
                  ) : null}
                </div>
                <Button
                  kind="ghost"
                  size="sm"
                  disabled={lines.length === 1}
                  onClick={() => patchFields({ lines: lines.filter((_, i) => i !== index) })}
                >
                  Remove
                </Button>
              </div>
            ))}
          </div>
        </div>
        <div>
          <Button kind="ghost" size="sm" onClick={() => patchFields({ lines: [...lines, emptyLine()] })}>
            Add line
          </Button>
        </div>
        <div aria-live="polite" style={{ ...amountCell, display: "grid", gap: "0.25rem" }}>
          {totals.vat ? (
            <>
              <p className="cds--type-body-01">Net {formatCurrencyAmount(totals.net, code)}</p>
              <p className="cds--type-body-01">VAT {formatCurrencyAmount(totals.vat, code)}</p>
            </>
          ) : null}
          <p className="cds--type-productive-heading-02">Total {formatCurrencyAmount(totals.total, code)}</p>
          {foreign ? (
            <p className="cds--type-body-01">
              {totals.totalZar === null
                ? "Enter the FX rate to see the total in ZAR."
                : `${formatZarAmount(totals.totalZar)} at ${fxToZar.trim()}`}
            </p>
          ) : null}
        </div>
      </Stack>

      {editing ? null : (
        <Stack gap={4}>
          <p className="cds--type-productive-heading-02">Attachments</p>
          <FileUploaderDropContainer
            accept={["application/pdf", ".pdf", "image/png", ".png", "image/jpeg", ".jpg", ".jpeg"]}
            labelText="Drag a PDF or image here, or click to choose. Add as many as you need."
            multiple
            onAddFiles={(_, { addedFiles }) =>
              setFiles((current) => [...current, ...addedFiles.filter((file) => !file.invalidFileType)])
            }
          />
          {files.map((file, index) => (
            <FileUploaderItem
              key={`${file.name}-${index}`}
              name={file.name}
              status="edit"
              onDelete={() => setFiles((current) => current.filter((_, i) => i !== index))}
            />
          ))}
        </Stack>
      )}

      <TextArea
        id="bill-notes"
        labelText="Notes"
        helperText="Staff only."
        rows={3}
        maxLength={4000}
        value={notes}
        onChange={(event) => patchFields({ notes: event.target.value })}
      />

      <div style={{ display: "flex", flexWrap: "wrap", gap: "0.75rem", justifyContent: "flex-end" }}>
        {savedId ? (
          <Button as={Link} href={`/bills/${savedId}`}>Open bill</Button>
        ) : editing ? (
          <>
            <Button as={Link} kind="ghost" href={`/bills/${editing}`}>
              Cancel
            </Button>
            <Button disabled={saving || !formValid} onClick={() => void save("draft")}>
              {saving ? "Saving…" : "Save changes"}
            </Button>
          </>
        ) : (
          <>
            <Button as={Link} kind="ghost" href="/bills">
              Cancel
            </Button>
            <Button kind="secondary" disabled={saving || !formValid} onClick={() => void save("draft")}>
              Save draft
            </Button>
            <Button disabled={saving || !formValid} onClick={() => void save("approved")}>
              {saving ? "Saving…" : "Save and approve"}
            </Button>
          </>
        )}
      </div>
    </Stack>
  );
}
