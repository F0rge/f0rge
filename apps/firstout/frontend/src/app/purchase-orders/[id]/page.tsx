"use client";

import { formatCurrencyAmount } from "@/lib/money";
import { BILL_STATUS } from "@/lib/payment-status";
import Link from "next/link";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite } from "@/lib/query-client";
import { PurchaseOrderDetailLoading } from "./loading-layout";
import {
  Button,
  Modal,
  NumberInput,
  Select,
  SelectItem,
  Stack,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import {
  BackButton,
  createDocumentPage,
  DocumentTitle,
  type DocumentPageProps,
} from "@/components/document-page/document-page";
import { DocumentNotice, DocumentTable, PdfField, textFields, type DocumentColumn } from "@/components/document-page/document-parts";
import { emptyLineSku, LineSkuModal, lineSkuPayload, type LineSkuDraft } from "@/components/document-page/line-sku-modal";
import {
  ApiError,
  PO_STATUS_LABELS,
  type BillStatus,
  approvePurchaseOrder,
  can,
  canMutateBooks,
  canMutateCatalogue,
  canRaisePo,
  canReceive,
  createPurchaseOrderLineSku,
  downloadPackingSheet,
  downloadPurchaseOrder,
  getPurchaseOrder,
  landPurchaseOrder,
  listSkuOptions,
  getSupplier,
  markOnWater,
  rejectPurchaseOrder,
  updatePurchaseOrderLines,
  type PurchaseOrder,
  type SkuOption,
} from "@/lib/api";
import { fieldErrors } from "@/lib/catalogue-list-view";
import { SkuLink } from "@/components/sku-link";
import { queryKeys } from "@/lib/queries";
import { formatSourceAmount, sourceReportAmountText } from "@/lib/source-history";
import {
  displayFabric,
  changeSupplierCodeSku,
  editSupplierCode,
  prefillSupplierCode,
  type SupplierCodeLine,
} from "@/lib/po-supplier-code";

const landingKinds = ["factory", "freight", "clearance"] as const;
type LandingKind = (typeof landingKinds)[number];

type BillForm = {
  invoice_number: string;
  amount: string;
  currency: string;
  file: File | null;
};

const emptyBill = (currency: string): BillForm => ({
  invoice_number: "",
  amount: "",
  currency,
  file: null,
});

/** Factory and freight are billed in the supplier's currency, clearance in rand. */
const emptyBills = (currency: string): Record<LandingKind, BillForm> => ({
  factory: emptyBill(currency),
  freight: emptyBill(currency),
  clearance: emptyBill("ZAR"),
});

type DraftLine = SupplierCodeLine & {
  id?: string;
  description: string;
  notes: string;
  qty: number | "";
  factory_unit_amount: string;
};

type SkuDraft = LineSkuDraft & { other_material_ids: string[] };

const blankSkuDraft: SkuDraft = { ...emptyLineSku, other_material_ids: [] };

function draftsFromOrder(order: PurchaseOrder): DraftLine[] {
  return order.lines.map((line) => ({
    key: line.id,
    id: line.id,
    sku_id: line.sku_id ?? "",
    supplier_code: line.supplier_code ?? "",
    supplierCodeTouched: Boolean(line.supplier_code?.trim()),
    description: line.description ?? "",
    notes: line.notes ?? "",
    qty: line.qty,
    factory_unit_amount: line.factory_unit_amount ?? "",
  }));
}

function placeholderRef(supplierCode: string, description: string): string {
  const fromCode = supplierCode.trim().replace(/\s+/g, "-").slice(0, 64);
  if (fromCode) {
    return fromCode;
  }
  const slug = description
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64);
  return slug || "NEW-SKU";
}

function skuDefaults(line: DraftLine): SkuDraft {
  const ref = placeholderRef(line.supplier_code, line.description);
  const tagged = `csv:${ref}`.slice(0, 64);
  return {
    ...blankSkuDraft,
    our_ref: ref,
    our_barcode: tagged,
    name: line.description.trim() || ref,
    design: tagged,
  };
}

const back = { href: "/purchase-orders", label: "Back to purchase orders" };

/** The page waits for the supplier too: its currency starts the landing bills. */
function useOrderSupplier(order: PurchaseOrder | undefined) {
  const query = useQuery({
    queryKey: ["suppliers", "detail", order?.supplier_id],
    queryFn: () => getSupplier(order!.supplier_id),
    enabled: Boolean(order),
  });
  return { supplier: query.data, supplierCurrent: currentForWrite(query), pending: query.isLoading, error: query.error };
}

type OrderLine = PurchaseOrder["lines"][number];

function lineColumns(order: PurchaseOrder): DocumentColumn<OrderLine>[] {
  const ids = order.lines.flatMap((row) => (row.sku_id ? [row.sku_id] : []));
  return [
    {
      header: "Our ref",
      cell: (line) => line.sku_id && line.our_ref
        ? <SkuLink id={line.sku_id} context={{ ids, label: order.po_number }}>{line.our_ref}</SkuLink>
        : (line.our_ref ?? "—"),
    },
    { header: "Supplier code", cell: (line) => line.supplier_code ?? "—" },
    { header: "Description", cell: (line) => line.description ?? line.name },
    { header: "Name", cell: (line) => line.name },
    { header: "Finish", cell: (line) => displayFabric(line.fabric) ?? "" },
    { header: "Qty", cell: (line) => line.qty },
    { header: "Factory unit", cell: (line) => formatSourceAmount(line.factory_unit_amount, order, (value) => value) },
    {
      header: "Unit cost ZAR",
      cell: (line) => !order.source_amounts_known
        ? "Not provided in source"
        : line.unit_cost_zar ?? (order.is_archive ? "Not provided in source" : "—"),
    },
  ];
}

/** An imported order's own cost figures, as the source report printed them. */
function sourceColumns(order: PurchaseOrder): DocumentColumn<OrderLine>[] {
  const header = (label: string) => (
    <>
      {label}
      {!order.source_currency_known ? <div className="cds--type-helper-text-01">Currency not provided in source</div> : null}
    </>
  );
  return [
    { header: header("Original report cost"), cell: (line) => sourceReportAmountText(line.source_cost) },
    { header: header("Original report total"), cell: (line) => sourceReportAmountText(line.source_total) },
  ];
}

export default createDocumentPage({
  // Same keys as the order beside the list, so opening it shows at once.
  queryKey: (id) => ["purchase-orders", "detail", id],
  load: (id) => getPurchaseOrder(id),
  loadFailure: "Failed to load purchase order.",
  refreshes: [["purchase-orders"]],
  useRelated: useOrderSupplier,
  Loading: PurchaseOrderDetailLoading,
  Missing: ({ retry }) => (
    <Stack gap={6}>
      <div><BackButton {...back} /></div>
      <DocumentNotice kind="error" title="Purchase order unavailable" subtitle="Purchase order could not be loaded." />
      <div>
        <Button kind="tertiary" size="sm" onClick={retry}>
          Retry
        </Button>
      </div>
    </Stack>
  ),
  Page: PurchaseOrderDetail,
});

function PurchaseOrderDetail({
  data: order, visible, related: { supplier, supplierCurrent }, user, current, latest, busy, run, save, setError, messages,
}: DocumentPageProps<PurchaseOrder, ReturnType<typeof useOrderSupplier>>) {
  const router = useRouter();
  const canRaise = canRaisePo(user);
  const canRecv = canReceive(user);
  const canApprovePo = can(user, "users.manage");
  const canEditLines = canMutateCatalogue(user) || canApprovePo;
  const client = useQueryClient();
  const setOrder = (updated: PurchaseOrder) => {
    const saved = save(() => updated);
    if (saved) seedDrafts(saved);
  };
  const [skus, setSkus] = useState<SkuOption[]>([]);
  const [draftLines, setDraftLines] = useState<DraftLine[]>([]);
  const [supplierRef, setSupplierRef] = useState("");
  const [headerNotes, setHeaderNotes] = useState("");
  const [skuOpen, setSkuOpen] = useState(false);
  const [skuLineKey, setSkuLineKey] = useState<string | null>(null);
  const [skuDraft, setSkuDraft] = useState<SkuDraft>(blankSkuDraft);
  const [skuFieldErrors, setSkuFieldErrors] = useState<Record<string, string>>({});
  const { confirm, confirmation } = useActionConfirmation();
  const [landOpen, setLandOpen] = useState(false);
  const [fxToZar, setFxToZar] = useState("");
  const [bills, setBills] = useState(() => emptyBills("USD"));

  function seedDrafts(source: PurchaseOrder) {
    setSource(source);
    setDraftLines(draftsFromOrder(source));
    setSupplierRef(source.supplier_ref ?? "");
    setHeaderNotes(source.notes ?? "");
  }
  const [source, setSource] = useState<PurchaseOrder | null>(null);
  if (current && !source) seedDrafts(order);
  // A refresh can change an unedited line. Preserve the draft, but replacing all lines
  // must start from the revised order. TanStack shares unchanged line arrays.
  const draftCurrent = current && source?.lines === order.lines &&
    source?.supplier_ref === order.supplier_ref && source?.notes === order.notes;

  const editingPending = current && !order.is_archive && order.status === "pending_approval" && canEditLines;

  useEffect(() => {
    if (!editingPending) return;
    let cancelled = false;
    void listSkuOptions("all").then((data) => {
      if (cancelled) return;
      setSkus(data);
      for (const line of order.lines) {
        const sku = data.find((item) => item.id === line.sku_id);
        if (sku && !line.supplier_code?.trim()) {
          void prefillSupplierCode(setDraftLines, line.id, order.supplier_id, sku);
        }
      }
    }).catch((reason: unknown) => {
      if (!cancelled) setError(reason instanceof Error ? reason.message : "Couldn't load SKU choices. Reload this page to try again.");
    });
    return () => { cancelled = true; };
  }, [editingPending, order, setError]);

  function onDraftSkuPicked(key: string, skuId: string) {
    setDraftLines((current) => current.map((line) => line.key === key ? changeSupplierCodeSku(line, skuId) : line));
    const sku = skus.find((item) => item.id === skuId);
    if (sku) void prefillSupplierCode(setDraftLines, key, order.supplier_id, sku);
  }

  function retrySupplierCode(line: DraftLine) {
    const sku = skus.find((item) => item.id === line.sku_id);
    if (sku) void prefillSupplierCode(setDraftLines, line.key, order.supplier_id, sku);
  }

  async function handleReject() {
    const now = latest();
    if (!now || now !== order || now.is_archive || now.status !== "pending_approval") {
      throw new Error("The purchase order is refreshing or has changed. Close this dialog and review the order again.");
    }
    await run(null, async () => setOrder(await rejectPurchaseOrder(now.id)));
  }

  function openLandModal() {
    setFxToZar("");
    setBills(emptyBills(supplier?.default_currency ?? "USD"));
    setError(null);
    setLandOpen(true);
  }

  function billValid(bill: BillForm): boolean {
    return Boolean(bill.invoice_number.trim() && bill.amount.trim() && bill.currency.trim() && bill.file);
  }

  const foreignCurrencies = new Set(
    landingKinds
      .map((kind) => bills[kind].currency.trim().toUpperCase())
      .filter((currency) => currency && currency !== "ZAR"),
  );
  const mixedForeignCurrencies = foreignCurrencies.size > 1;
  const landValid =
    supplierCurrent && !mixedForeignCurrencies && fxToZar.trim() && landingKinds.every((kind) => billValid(bills[kind]));

  async function handleLand() {
    if (!current || order.is_archive || !landValid) return;
    await run("Failed to land costs.", async () => {
      const formData = new FormData();
      formData.append("fx_to_zar", fxToZar.trim());
      for (const kind of landingKinds) {
        const bill = bills[kind];
        formData.append(`${kind}_invoice_number`, bill.invoice_number.trim());
        formData.append(`${kind}_amount`, bill.amount.trim());
        formData.append(`${kind}_currency`, bill.currency.trim());
        formData.append(`${kind}_file`, bill.file as File);
      }
      setOrder(await landPurchaseOrder(order.id, formData));
      setLandOpen(false);
    });
  }

  function updateDraft(key: string, patch: Partial<DraftLine>) {
    setDraftLines((current) =>
      current.map((line) => (line.key === key ? { ...line, ...patch } : line)),
    );
  }

  const lineText = (line: DraftLine) =>
    textFields<DraftLine>(line, (patch) => updateDraft(line.key, patch));

  function addDraftLine() {
    setDraftLines((current) => [
      ...current,
      {
        key: crypto.randomUUID(),
        sku_id: "",
        supplier_code: "",
        supplierCodeTouched: false,
        description: "",
        notes: "",
        qty: "",
        factory_unit_amount: "",
      },
    ]);
  }

  function removeDraftLine(key: string) {
    setDraftLines((current) => (current.length > 1 ? current.filter((line) => line.key !== key) : current));
  }

  const draftsValid = draftLines.every(
    (line) =>
      (line.sku_id || line.description.trim()) &&
      typeof line.qty === "number" &&
      line.qty > 0 &&
      line.factory_unit_amount.trim() !== "" &&
      !line.supplierCodeLookup,
  );

  async function handleSaveLines() {
    if (!draftCurrent || !draftsValid) return;
    await run("Failed to save the lines.", async () => {
      setOrder(await updatePurchaseOrderLines(order.id, {
        supplier_ref: supplierRef.trim() || null,
        notes: headerNotes.trim() || null,
        lines: draftLines.map((line) => ({
          id: line.id,
          sku_id: line.sku_id || null,
          supplier_code: line.supplier_code.trim() || null,
          description: line.description.trim() || null,
          notes: line.notes.trim() || null,
          qty: line.qty as number,
          factory_unit_amount: line.factory_unit_amount.trim(),
        })),
      }));
    });
  }

  function openSkuModal(line: DraftLine) {
    if (!line.id) {
      setError("Save the line first, then create its SKU.");
      return;
    }
    setSkuLineKey(line.key);
    setSkuDraft(skuDefaults(line));
    setSkuFieldErrors({});
    setError(null);
    setSkuOpen(true);
  }

  const skuDraftValid =
    skuDraft.our_ref.trim() &&
    skuDraft.our_barcode.trim() &&
    skuDraft.name.trim() &&
    skuDraft.design.trim();

  async function handleCreateSku() {
    if (!draftCurrent || order.status !== "pending_approval" || order.is_archive || !skuDraftValid) return;
    const lineId = draftLines.find((entry) => entry.key === skuLineKey)?.id;
    if (!lineId) {
      setError("Save the line first, then create its SKU.");
      return;
    }
    setSkuFieldErrors({});
    await run("Failed to create the SKU.", async () => {
      setOrder(await createPurchaseOrderLineSku(order.id, lineId, {
        ...lineSkuPayload(skuDraft),
        other_material_ids: skuDraft.other_material_ids,
      }));
      setSkuOpen(false);
      void client.invalidateQueries({ queryKey: queryKeys.skus });
    }, {
      onError: (err) => {
        if (!(err instanceof ApiError)) return;
        const fields = fieldErrors(err.detail);
        setSkuFieldErrors(fields);
        // The fields say it; no second message in the page's notice.
        if (Object.keys(fields).length) setError(null);
      },
    });
  }

  function renderBillSection(kind: LandingKind) {
    const patch = (change: Partial<BillForm>) =>
      setBills((current) => ({ ...current, [kind]: { ...current[kind], ...change } }));
    const text = textFields(bills[kind], patch);
    return (
      <Stack key={kind} gap={4}>
        <p className="cds--type-productive-heading-02">{`${kind[0].toUpperCase()}${kind.slice(1)}`}</p>
        <TextInput id={`${kind}-invoice`} labelText="Invoice number" {...text("invoice_number")} required />
        <TextInput id={`${kind}-amount`} labelText="Amount" {...text("amount")} required />
        <TextInput id={`${kind}-currency`} labelText="Currency" {...text("currency")} required />
        <PdfField file={bills[kind].file} onChange={(file) => patch({ file })} labelText="Upload PDF" />
      </Stack>
    );
  }

  if (!visible) return null;

  const poWorkflowOpen =
    !order.is_archive && order.status !== "pending_approval" && order.status !== "rejected";
  const missingSkus = order.needs_sku_count;

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <BackButton {...back} />
        <DocumentTitle
          number={order.po_number}
          party={<>{order.supplier_name} · {PO_STATUS_LABELS[order.status]}</>}
        >
          {order.supplier_ref ? (
            <p className="cds--type-body-01">Supplier reference {order.supplier_ref}</p>
          ) : null}
          {order.notes ? <p className="cds--type-body-01">{order.notes}</p> : null}
          {order.status !== "rejected" && order.source_currency_known ? (
            <div style={{ marginTop: "1rem" }}>
              <Button
                kind="secondary"
                disabled={busy}
                onClick={() => void run(
                  "Failed to download the purchase order.",
                  () => downloadPurchaseOrder(order.id, order.po_number),
                )}
              >
                Download purchase order
              </Button>
            </div>
          ) : null}
        </DocumentTitle>
      </div>

      {order.is_archive ? (
        <DocumentNotice
          kind="info"
          title="This is imported history"
          subtitle={
            !order.source_amounts_known
              ? `This order is read-only. Operational prices are not available. Original report Cost and Total are preserved separately.${!order.source_currency_known ? " Currency not provided in source." : ""}`
              : !order.source_currency_known
                ? "This order is read-only. Currency not provided in source; factory amounts are shown exactly as supplied, without conversion to ZAR."
                : "This order is read-only and preserves the source order details."
          }
        />
      ) : null}

      {messages}

      {!order.is_archive && missingSkus > 0 ? (
        <DocumentNotice
          kind="warning"
          title="Needs SKUs"
          subtitle={`${missingSkus} ${missingSkus === 1 ? "line still needs" : "lines still need"} a SKU. Approve stays off until each highlighted line has one.`}
        />
      ) : null}

      {!order.is_archive && order.status === "pending_approval" && canApprovePo ? (
        <Stack gap={4} orientation="horizontal">
          <Button
            disabled={!draftCurrent || busy || missingSkus > 0}
            onClick={() => void run(
              "Failed to approve purchase order.",
              async () => setOrder(await approvePurchaseOrder(order.id)),
            )}
          >
            Approve
          </Button>
          <Button
            kind="danger--tertiary"
            disabled={!current || busy}
            onClick={(event) => confirm(event.currentTarget, {
              heading: "Reject purchase order?",
              description: `${order.po_number} will be marked Rejected and can no longer be approved.`,
              primaryText: "Reject purchase order",
              danger: true,
              secondaryText: "Keep order",
              onSubmit: handleReject,
            })}
          >
            Reject
          </Button>
        </Stack>
      ) : null}

      {poWorkflowOpen ? (
        <>
          <Stack gap={4} orientation="horizontal">
            <Button
              kind="secondary"
              disabled={busy}
              onClick={() => void run(
                "Failed to download packing sheet.",
                () => downloadPackingSheet(order.id, order.po_number),
              )}
            >
              Download packing sheet
            </Button>
            {canRaise && order.status === "open" ? (
              <Button
                disabled={!current || busy}
                onClick={() => void run("Failed to mark on water.", async () => setOrder(await markOnWater(order.id)))}
              >
                Mark on water
              </Button>
            ) : null}
            {canRaise && order.status === "on_water" ? (
              <Button disabled={!current || !supplierCurrent || busy} onClick={openLandModal}>
                Land costs
              </Button>
            ) : null}
            {canRecv && order.status === "landed" ? (
              <Button
                kind="primary"
                disabled={!current || busy}
                onClick={() => router.push(`/receive?po=${order.id}`)}
              >
                Receive
              </Button>
            ) : null}
          </Stack>
          <p className="cds--type-helper-text-01">
            Download or print. The app does not send email.
          </p>
        </>
      ) : null}

      {editingPending ? (
        <Stack gap={5}>
          {!draftCurrent && (
            <>
              <DocumentNotice kind="warning" title="This purchase order changed" subtitle="Reload the current lines before saving your edits." />
              <Button kind="ghost" size="sm" onClick={() => seedDrafts(order)}>Reload lines</Button>
            </>
          )}
          <TextInput
            id="po-edit-supplier-ref"
            labelText="Supplier reference"
            value={supplierRef}
            onChange={(event) => setSupplierRef(event.target.value)}
          />
          <TextArea
            id="po-edit-notes"
            labelText="Notes"
            value={headerNotes}
            onChange={(event) => setHeaderNotes(event.target.value)}
          />
          <DocumentTable
            title="Lines"
            description="Fill in a SKU, or create one, before approval"
            rows={draftLines}
            rowKey={(line) => line.key}
            rowStyle={(line) => (line.sku_id ? undefined : { background: "var(--cds-highlight)" })}
            columns={[
              {
                header: "SKU",
                cell: (line) => (
                  <Select
                    id={`edit-sku-${line.key}`}
                    labelText="SKU"
                    hideLabel
                    value={line.sku_id}
                    onChange={(event) => onDraftSkuPicked(line.key, event.target.value)}
                  >
                    <SelectItem value="" text="No SKU yet" />
                    {skus.filter((sku) => !sku.is_archived || sku.id === line.sku_id).map((sku) => (
                      <SelectItem
                        key={sku.id}
                        value={sku.id}
                        text={`${sku.our_ref} — ${sku.name}${sku.is_archived ? " (Archived — existing line)" : ""}`}
                      />
                    ))}
                  </Select>
                ),
              },
              {
                header: "Supplier code",
                cell: (line) => (
                  <>
                    <TextInput
                      id={`edit-code-${line.key}`}
                      labelText="Supplier code"
                      hideLabel
                      value={line.supplier_code}
                      helperText={line.supplierCodeLookup?.status === "loading" ? "Checking supplier code…" : undefined}
                      invalid={line.supplierCodeLookup?.status === "error"}
                      invalidText={line.supplierCodeLookup?.error}
                      onChange={(event) => setDraftLines((current) => current.map((row) =>
                        row.key === line.key ? editSupplierCode(row, event.target.value) : row))}
                    />
                    {line.supplierCodeLookup?.status === "error" ? (
                      <Button kind="ghost" size="sm" onClick={() => retrySupplierCode(line)}>Retry supplier code</Button>
                    ) : null}
                  </>
                ),
              },
              {
                header: "Description",
                cell: (line) => (
                  <TextInput id={`edit-desc-${line.key}`} labelText="Description" hideLabel {...lineText(line)("description")} />
                ),
              },
              {
                header: "Finish",
                cell: (line) => displayFabric(
                  skus.find((sku) => sku.id === line.sku_id)?.fabric ??
                    order.lines.find((row) => row.id === line.id)?.fabric,
                ) ?? "",
              },
              {
                header: "Qty",
                cell: (line) => (
                  <NumberInput
                    id={`edit-qty-${line.key}`}
                    label="Qty"
                    hideLabel
                    min={1}
                    value={line.qty}
                    onChange={(_, { value }) => updateDraft(line.key, { qty: value === "" ? "" : Number(value) })}
                  />
                ),
              },
              {
                header: "Factory unit",
                cell: (line) => (
                  <TextInput
                    id={`edit-price-${line.key}`}
                    labelText="Factory unit"
                    hideLabel
                    {...lineText(line)("factory_unit_amount")}
                  />
                ),
              },
              {
                header: "Notes",
                cell: (line) => (
                  <TextInput id={`edit-notes-${line.key}`} labelText="Notes" hideLabel {...lineText(line)("notes")} />
                ),
              },
              {
                cell: (line) => (
                  <div style={{ display: "flex", gap: "0.25rem" }}>
                    {!line.sku_id ? (
                      <Button kind="tertiary" size="sm" disabled={!current || busy} onClick={() => openSkuModal(line)}>
                        Create SKU
                      </Button>
                    ) : null}
                    <Button
                      kind="ghost"
                      size="sm"
                      disabled={draftLines.length < 2}
                      onClick={() => removeDraftLine(line.key)}
                    >
                      Remove
                    </Button>
                  </div>
                ),
              },
            ]}
          />
          <Stack gap={4} orientation="horizontal">
            <Button kind="ghost" onClick={addDraftLine}>
              Add line
            </Button>
            <Button disabled={!draftCurrent || busy || !draftsValid} onClick={() => void handleSaveLines()}>
              {busy ? "Saving…" : "Save lines"}
            </Button>
          </Stack>
        </Stack>
      ) : (
        <DocumentTable
          title="Lines"
          description="PO line items"
          rows={order.lines}
          rowKey={(line) => line.id}
          rowStyle={(line) => (line.needs_sku ? { background: "var(--cds-highlight)" } : undefined)}
          columns={[...lineColumns(order), ...(order.is_archive ? sourceColumns(order) : [])]}
        />
      )}

      {order.bills.length > 0 ? (
        <DocumentTable
          title="Landing bills"
          description="Factory, freight, and clearance"
          rows={order.bills}
          rowKey={(bill, index) => `${bill.kind}-${index}`}
          columns={[
            { header: "Kind", cell: (bill) => bill.kind },
            { header: "Invoice number", cell: (bill) => bill.invoice_number },
            { header: "Amount", cell: (bill) => formatCurrencyAmount(bill.amount, bill.currency) },
            { header: "Currency", cell: (bill) => bill.currency },
            {
              header: "Books bill",
              // One Books bill per landing invoice: link it, or offer to capture it.
              cell: (bill) => bill.bill_id ? (
                <Link href={`/bills/${bill.bill_id}`}>
                  {order.linked_bills?.find((link) => link.id === bill.bill_id)?.bill_number ?? "Open bill"}
                </Link>
              ) : canMutateBooks(user) && !order.is_archive ? (
                <Link href={`/bills/new?po=${order.id}&landing=${bill.kind}`}>Create bill</Link>
              ) : "—",
            },
          ]}
        />
      ) : null}
      {order.linked_bills?.length ? (
        <Stack gap={3}>
          <p className="cds--type-productive-heading-02">Bills for this order</p>
          <ul>
            {order.linked_bills.map((link) => (
              <li key={link.id} className="cds--type-body-01">
                <Link href={`/bills/${link.id}`}>{link.bill_number}</Link> · {link.supplier_name} · Ref{" "}
                {link.supplier_ref} · {BILL_STATUS[link.status as BillStatus]?.label ?? link.status}
              </li>
            ))}
          </ul>
        </Stack>
      ) : null}

      <LineSkuModal
        open={skuOpen}
        idPrefix="line-sku"
        busy={busy}
        disabled={!draftCurrent || !skuDraftValid}
        draft={skuDraft}
        patch={(patch) => setSkuDraft((draft) => ({ ...draft, ...patch }))}
        errors={skuFieldErrors}
        summariseErrors
        barcodeHelp="Prefilled like a catalogue import. Change it if you have the real barcode."
        colourLabel="Colour name (optional)"
        colourHelp="What customers read, such as Oat. With the main material it makes the finish."
        otherMaterials={{
          ids: skuDraft.other_material_ids,
          onChange: (ids) => setSkuDraft((draft) => ({ ...draft, other_material_ids: ids })),
        }}
        onClose={() => setSkuOpen(false)}
        onSubmit={() => void handleCreateSku()}
      />

      <Modal
        open={landOpen}
        modalHeading="Land costs"
        primaryButtonText={busy ? "Landing…" : "Land"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || busy || !landValid}
        onRequestClose={() => setLandOpen(false)}
        onRequestSubmit={() => void handleLand()}
        size="lg"
      >
        <Stack gap={6}>
          {mixedForeignCurrencies ? (
            <DocumentNotice
              kind="error"
              title="One exchange rate can only convert one foreign currency."
              subtitle="Check the currencies on the bills before landing."
            />
          ) : null}
          <TextInput
            id="land-fx"
            labelText="FX to ZAR"
            helperText="ZAR per 1 unit of foreign currency"
            value={fxToZar}
            onChange={(event) => setFxToZar(event.target.value)}
            required
          />
          {landingKinds.map(renderBillSection)}
        </Stack>
      </Modal>
    </Stack>
  );
}
