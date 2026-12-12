"use client";

import { formatCurrencyAmount } from "@/lib/money";
import { BILL_STATUS } from "@/lib/payment-status";
import Link from "next/link";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";
import { ErrorNotice } from "@/components/error-notice";
import {
  landingBillColumns,
  purchaseOrderLineColumns,
  PurchaseOrderDetailLoading,
} from "./loading-layout";
import {
  Button,
  FileUploaderDropContainer,
  FileUploaderItem,
  InlineNotification,
  Modal,
  NumberInput,
  Select,
  SelectItem,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useParams, useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";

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
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { CategoryPicker } from "@/components/catalogue-lists/category-picker";
import { useCategories, useMaterials } from "@/components/catalogue-lists/hooks";
import { MaterialPicker } from "@/components/catalogue-lists/material-picker";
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

type DraftLine = SupplierCodeLine & {
  id?: string;
  description: string;
  notes: string;
  qty: number | "";
  factory_unit_amount: string;
};

type SkuDraft = {
  our_ref: string;
  our_barcode: string;
  name: string;
  design: string;
  category_id: string;
  subcategory_id: string;
  colour_name: string;
  main_material_id: string;
  other_material_ids: string[];
};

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
    our_ref: ref,
    our_barcode: tagged,
    name: line.description.trim() || ref,
    design: tagged,
    category_id: "",
    subcategory_id: "",
    colour_name: "",
    main_material_id: "",
    other_material_ids: [],
  };
}

const blankSkuDraft = (): SkuDraft => ({
  our_ref: "",
  our_barcode: "",
  name: "",
  design: "",
  category_id: "",
  subcategory_id: "",
  colour_name: "",
  main_material_id: "",
  other_material_ids: [],
});

export default function PurchaseOrderDetailPage() {
  const params = useParams<{ id: string }>();
  return <PurchaseOrderDetail key={params.id} id={params.id} />;
}

function PurchaseOrderDetail({ id }: { id: string }) {
  const router = useRouter();
  const { user } = useAuth();
  const canRaise = canRaisePo(user);
  const canRecv = canReceive(user);
  const canApprovePo = can(user, "users.manage");
  const canEditLines = canMutateCatalogue(user) || canApprovePo;
  const client = useQueryClient();
  // Same keys as the order beside the list, so opening it shows at once.
  const detailKey = ["purchase-orders", "detail", id];
  const detail = useQuery({
    queryKey: detailKey,
    queryFn: () => getPurchaseOrder(id),
    enabled: Boolean(user && id),
  });
  const current = currentForWrite(detail);
  const order = detail.data;
  const setOrder = (updated: PurchaseOrder) => {
    const saved = client.setQueryData<PurchaseOrder>(detailKey, updated);
    if (saved) seedDrafts(saved);
    // Also restarts a load still in flight from before this change, which would undo it.
    void client.invalidateQueries({ queryKey: ["purchase-orders"] });
  };
  const supplierQuery = useQuery({
    queryKey: ["suppliers", "detail", order?.supplier_id],
    queryFn: () => getSupplier(order!.supplier_id),
    enabled: Boolean(order),
  });
  const supplier = supplierQuery.data;
  const [skus, setSkus] = useState<SkuOption[]>([]);
  const [draftLines, setDraftLines] = useState<DraftLine[]>([]);
  const [supplierRef, setSupplierRef] = useState("");
  const [headerNotes, setHeaderNotes] = useState("");
  const [skuOpen, setSkuOpen] = useState(false);
  const [skuLineKey, setSkuLineKey] = useState<string | null>(null);
  const [skuDraft, setSkuDraft] = useState<SkuDraft>(blankSkuDraft());
  const [skuFieldErrors, setSkuFieldErrors] = useState<Record<string, string>>({});
  const categoryTree = useCategories("all", skuOpen);
  const materialList = useMaterials("all", skuOpen);
  const { error, setError } = usePageError(detail.error ?? supplierQuery.error, "Failed to load purchase order.");
  const { confirm, confirmation } = useActionConfirmation();
  const [actionLoading, setActionLoading] = useState(false);
  const [landOpen, setLandOpen] = useState(false);
  const [fxToZar, setFxToZar] = useState("");
  const [factoryBill, setFactoryBill] = useState<BillForm>(emptyBill("USD"));
  const [freightBill, setFreightBill] = useState<BillForm>(emptyBill("USD"));
  const [clearanceBill, setClearanceBill] = useState<BillForm>(emptyBill("ZAR"));

  function seedDrafts(source: PurchaseOrder) {
    setSource(source);
    setDraftLines(draftsFromOrder(source));
    setSupplierRef(source.supplier_ref ?? "");
    setHeaderNotes(source.notes ?? "");
  }
  const [source, setSource] = useState<PurchaseOrder | null>(null);
  if (order && current && !source) seedDrafts(order);
  // A refresh can change an unedited line. Preserve the draft, but replacing all lines
  // must start from the revised order. TanStack shares unchanged line arrays.
  const draftCurrent = current && source?.lines === order?.lines &&
    source?.supplier_ref === order?.supplier_ref && source?.notes === order?.notes;

  const editingPending = Boolean(current && order && !order.is_archive && order.status === "pending_approval" && canEditLines);

  useEffect(() => {
    if (!editingPending || !order) return;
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

  async function handleDownload() {
    if (!order || order.is_archive) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      await downloadPackingSheet(order.id, order.po_number);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download packing sheet.");
    } finally {
      setActionLoading(false);
    }
  }

  async function handleDownloadPurchaseOrder() {
    if (!order || !order.source_currency_known) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      await downloadPurchaseOrder(order.id, order.po_number);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to download the purchase order.");
    } finally {
      setActionLoading(false);
    }
  }

  function onDraftSkuPicked(key: string, skuId: string) {
    setDraftLines((current) => current.map((line) => line.key === key ? changeSupplierCodeSku(line, skuId) : line));
    const sku = skus.find((item) => item.id === skuId);
    if (sku && order) void prefillSupplierCode(setDraftLines, key, order.supplier_id, sku);
  }

  function retrySupplierCode(line: DraftLine) {
    const sku = skus.find((item) => item.id === line.sku_id);
    if (sku && order) void prefillSupplierCode(setDraftLines, line.key, order.supplier_id, sku);
  }

  async function handleApprove() {
    if (!draftCurrent || !order || order.status !== "pending_approval" || order.is_archive || order.needs_sku_count > 0) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      const updated = await approvePurchaseOrder(order.id);
      setOrder(updated);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to approve purchase order.");
    } finally {
      setActionLoading(false);
    }
  }

  async function handleReject() {
    const latest = getCurrentQueryData<PurchaseOrder>(client, detailKey);
    if (!latest || latest !== order || latest.is_archive || latest.status !== "pending_approval") {
      throw new Error("The purchase order is refreshing or has changed. Close this dialog and review the order again.");
    }
    setActionLoading(true);
    setError(null);
    try {
      const updated = await rejectPurchaseOrder(latest.id);
      setOrder(updated);
    } finally {
      setActionLoading(false);
    }
  }

  async function handleMarkOnWater() {
    if (!current || !order || order.is_archive) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      const updated = await markOnWater(order.id);
      setOrder(updated);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to mark on water.");
    } finally {
      setActionLoading(false);
    }
  }

  function openLandModal() {
    if (!current || !order || order.is_archive) return;
    const supplierCurrency = supplier?.default_currency ?? "USD";
    setFxToZar("");
    setFactoryBill(emptyBill(supplierCurrency));
    setFreightBill(emptyBill(supplierCurrency));
    setClearanceBill(emptyBill("ZAR"));
    setError(null);
    setLandOpen(true);
  }

  function billValid(bill: BillForm): boolean {
    return Boolean(bill.invoice_number.trim() && bill.amount.trim() && bill.currency.trim() && bill.file);
  }

  const foreignCurrencies = new Set(
    [factoryBill, freightBill, clearanceBill]
      .map((bill) => bill.currency.trim().toUpperCase())
      .filter((currency) => currency && currency !== "ZAR"),
  );
  const mixedForeignCurrencies = foreignCurrencies.size > 1;
  const landValid =
    currentForWrite(supplierQuery) && !mixedForeignCurrencies && fxToZar.trim() &&
    billValid(factoryBill) && billValid(freightBill) && billValid(clearanceBill);

  async function handleLand() {
    if (!current || !order || order.is_archive || !landValid) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      const formData = new FormData();
      formData.append("fx_to_zar", fxToZar.trim());
      formData.append("factory_invoice_number", factoryBill.invoice_number.trim());
      formData.append("factory_amount", factoryBill.amount.trim());
      formData.append("factory_currency", factoryBill.currency.trim());
      formData.append("factory_file", factoryBill.file as File);
      formData.append("freight_invoice_number", freightBill.invoice_number.trim());
      formData.append("freight_amount", freightBill.amount.trim());
      formData.append("freight_currency", freightBill.currency.trim());
      formData.append("freight_file", freightBill.file as File);
      formData.append("clearance_invoice_number", clearanceBill.invoice_number.trim());
      formData.append("clearance_amount", clearanceBill.amount.trim());
      formData.append("clearance_currency", clearanceBill.currency.trim());
      formData.append("clearance_file", clearanceBill.file as File);
      const updated = await landPurchaseOrder(order.id, formData);
      setOrder(updated);
      setLandOpen(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to land costs.");
    } finally {
      setActionLoading(false);
    }
  }

  function updateDraft(key: string, patch: Partial<DraftLine>) {
    setDraftLines((current) =>
      current.map((line) => (line.key === key ? { ...line, ...patch } : line)),
    );
  }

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
    if (!draftCurrent || !order || order.status !== "pending_approval" || order.is_archive || !draftsValid) {
      return;
    }
    setActionLoading(true);
    setError(null);
    try {
      const updated = await updatePurchaseOrderLines(order.id, {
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
      });
      setOrder(updated);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to save the lines.");
    } finally {
      setActionLoading(false);
    }
  }

  function openSkuModal(line: DraftLine) {
    if (!order || order.is_archive) return;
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
    if (!draftCurrent || !order || order.status !== "pending_approval" || order.is_archive || !skuLineKey || !skuDraftValid) {
      return;
    }
    const line = draftLines.find((entry) => entry.key === skuLineKey);
    if (!line?.id) {
      setError("Save the line first, then create its SKU.");
      return;
    }
    setActionLoading(true);
    setError(null);
    setSkuFieldErrors({});
    try {
      const updated = await createPurchaseOrderLineSku(order.id, line.id, {
        our_ref: skuDraft.our_ref.trim(),
        our_barcode: skuDraft.our_barcode.trim(),
        name: skuDraft.name.trim(),
        design: skuDraft.design.trim(),
        category_id: skuDraft.category_id || null,
        subcategory_id: skuDraft.subcategory_id || null,
        colour_name: skuDraft.colour_name.trim() || null,
        main_material_id: skuDraft.main_material_id || null,
        other_material_ids: skuDraft.other_material_ids,
      });
      setOrder(updated);
      setSkuOpen(false);
      void client.invalidateQueries({ queryKey: queryKeys.skus });
    } catch (err) {
      if (err instanceof ApiError) {
        const fields = fieldErrors(err.detail);
        setSkuFieldErrors(fields);
        if (!Object.keys(fields).length) setError(err.message);
      } else {
        setError(err instanceof Error ? err.message : "Failed to create the SKU.");
      }
    } finally {
      setActionLoading(false);
    }
  }

  function renderBillSection(
    label: string,
    bill: BillForm,
    setBill: (value: BillForm) => void,
    fileKey: string,
  ) {
    return (
      <Stack gap={4}>
        <p className="cds--type-productive-heading-02">{label}</p>
        <TextInput
          id={`${fileKey}-invoice`}
          labelText="Invoice number"
          value={bill.invoice_number}
          onChange={(event) => setBill({ ...bill, invoice_number: event.target.value })}
          required
        />
        <TextInput
          id={`${fileKey}-amount`}
          labelText="Amount"
          value={bill.amount}
          onChange={(event) => setBill({ ...bill, amount: event.target.value })}
          required
        />
        <TextInput
          id={`${fileKey}-currency`}
          labelText="Currency"
          value={bill.currency}
          onChange={(event) => setBill({ ...bill, currency: event.target.value })}
          required
        />
        <div>
          <p className="cds--label">PDF</p>
          <FileUploaderDropContainer
            accept={["application/pdf", ".pdf"]}
            labelText="Upload PDF"
            multiple={false}
            onAddFiles={(_, { addedFiles }) => {
              const file = addedFiles[0];
              if (file && !file.invalidFileType) {
                setBill({ ...bill, file });
              }
            }}
          />
          {bill.file ? (
            <FileUploaderItem
              name={bill.file.name}
              status="complete"
              onDelete={() => setBill({ ...bill, file: null })}
            />
          ) : null}
        </div>
      </Stack>
    );
  }

  if (detail.isPending || supplierQuery.isLoading) {
    return <PurchaseOrderDetailLoading />;
  }

  if (!order) {
    return (
      <Stack gap={6}>
        <div>
          <Button kind="ghost" size="sm" onClick={() => router.push("/purchase-orders")}>
            ← Back to purchase orders
          </Button>
        </div>
        <InlineNotification
          kind="error"
          title="Purchase order unavailable"
          subtitle="Purchase order could not be loaded."
          hideCloseButton
          lowContrast
        />
        <div>
          <Button kind="tertiary" size="sm" onClick={() => void detail.refetch()}>
            Retry
          </Button>
        </div>
      </Stack>
    );
  }

  const poWorkflowOpen =
    !order.is_archive && order.status !== "pending_approval" && order.status !== "rejected";
  const missingSkus = order.needs_sku_count;

  return (
    <Stack gap={6}>
      {confirmation}
      <div>
        <Button kind="ghost" size="sm" onClick={() => router.push("/purchase-orders")}>
          ← Back to purchase orders
        </Button>
        <h1 className="cds--type-productive-heading-04" style={{ marginTop: "0.5rem" }}>
          {order.po_number}
        </h1>
        <p className="cds--type-body-01">
          {order.supplier_name} · {PO_STATUS_LABELS[order.status]}
        </p>
        {order.supplier_ref ? (
          <p className="cds--type-body-01">Supplier reference {order.supplier_ref}</p>
        ) : null}
        {order.notes ? <p className="cds--type-body-01">{order.notes}</p> : null}
        {order.status !== "rejected" && order.source_currency_known ? (
          <div style={{ marginTop: "1rem" }}>
            <Button
              kind="secondary"
              disabled={actionLoading}
              onClick={() => void handleDownloadPurchaseOrder()}
            >
              Download purchase order
            </Button>
          </div>
        ) : null}
      </div>

      {order.is_archive ? (
        <InlineNotification
          kind="info"
          title="This is imported history"
          subtitle={
            !order.source_amounts_known
              ? `This order is read-only. Operational prices are not available. Original report Cost and Total are preserved separately.${!order.source_currency_known ? " Currency not provided in source." : ""}`
              : !order.source_currency_known
                ? "This order is read-only. Currency not provided in source; factory amounts are shown exactly as supplied, without conversion to ZAR."
                : "This order is read-only and preserves the source order details."
          }
          hideCloseButton
          lowContrast
        />
      ) : null}

      <ErrorNotice error={error} onClose={() => setError(null)} />

      {!order.is_archive && missingSkus > 0 ? (
        <InlineNotification
          kind="warning"
          title="Needs SKUs"
          subtitle={`${missingSkus} ${missingSkus === 1 ? "line still needs" : "lines still need"} a SKU. Approve stays off until each highlighted line has one.`}
          hideCloseButton
          lowContrast
        />
      ) : null}

      {!order.is_archive && order.status === "pending_approval" && canApprovePo ? (
        <Stack gap={4} orientation="horizontal">
          <Button
            disabled={!draftCurrent || actionLoading || missingSkus > 0}
            onClick={() => void handleApprove()}
          >
            Approve
          </Button>
          <Button
            kind="danger--tertiary"
            disabled={!current || actionLoading}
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
              disabled={actionLoading}
              onClick={() => void handleDownload()}
            >
              Download packing sheet
            </Button>
            {canRaise && order.status === "open" ? (
              <Button disabled={!current || actionLoading} onClick={() => void handleMarkOnWater()}>
                Mark on water
              </Button>
            ) : null}
            {canRaise && order.status === "on_water" ? (
              <Button disabled={!current || !currentForWrite(supplierQuery) || actionLoading} onClick={openLandModal}>
                Land costs
              </Button>
            ) : null}
            {canRecv && order.status === "landed" ? (
              <Button
                kind="primary"
                disabled={!current || actionLoading}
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
              <InlineNotification kind="warning" title="This purchase order changed" subtitle="Reload the current lines before saving your edits." hideCloseButton lowContrast />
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
          <TableContainer title="Lines" description="Fill in a SKU, or create one, before approval">
            <Table>
              <TableHead>
                <TableRow>
                  <TableHeader>SKU</TableHeader>
                  <TableHeader>Supplier code</TableHeader>
                  <TableHeader>Description</TableHeader>
                  <TableHeader>Finish</TableHeader>
                  <TableHeader>Qty</TableHeader>
                  <TableHeader>Factory unit</TableHeader>
                  <TableHeader>Notes</TableHeader>
                  <TableHeader></TableHeader>
                </TableRow>
              </TableHead>
              <TableBody>
                {draftLines.map((line) => (
                  <TableRow
                    key={line.key}
                    style={line.sku_id ? undefined : { background: "var(--cds-highlight)" }}
                  >
                    <TableCell>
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
                    </TableCell>
                    <TableCell>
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
                    </TableCell>
                    <TableCell>
                      <TextInput
                        id={`edit-desc-${line.key}`}
                        labelText="Description"
                        hideLabel
                        value={line.description}
                        onChange={(event) =>
                          updateDraft(line.key, { description: event.target.value })
                        }
                      />
                    </TableCell>
                    <TableCell>
                      {displayFabric(
                        skus.find((sku) => sku.id === line.sku_id)?.fabric ??
                          order.lines.find((row) => row.id === line.id)?.fabric,
                      ) ?? ""}
                    </TableCell>
                    <TableCell>
                      <NumberInput
                        id={`edit-qty-${line.key}`}
                        label="Qty"
                        hideLabel
                        min={1}
                        value={line.qty}
                        onChange={(_, { value }) =>
                          updateDraft(line.key, { qty: value === "" ? "" : Number(value) })
                        }
                      />
                    </TableCell>
                    <TableCell>
                      <TextInput
                        id={`edit-price-${line.key}`}
                        labelText="Factory unit"
                        hideLabel
                        value={line.factory_unit_amount}
                        onChange={(event) =>
                          updateDraft(line.key, { factory_unit_amount: event.target.value })
                        }
                      />
                    </TableCell>
                    <TableCell>
                      <TextInput
                        id={`edit-notes-${line.key}`}
                        labelText="Notes"
                        hideLabel
                        value={line.notes}
                        onChange={(event) => updateDraft(line.key, { notes: event.target.value })}
                      />
                    </TableCell>
                    <TableCell>
                      <div style={{ display: "flex", gap: "0.25rem" }}>
                        {!line.sku_id ? (
                          <Button
                            kind="tertiary"
                            size="sm"
                            disabled={!current || actionLoading}
                            onClick={() => openSkuModal(line)}
                          >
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
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </TableContainer>
          <Stack gap={4} orientation="horizontal">
            <Button kind="ghost" onClick={addDraftLine}>
              Add line
            </Button>
            <Button disabled={!draftCurrent || actionLoading || !draftsValid} onClick={() => void handleSaveLines()}>
              {actionLoading ? "Saving…" : "Save lines"}
            </Button>
          </Stack>
        </Stack>
      ) : (
      <TableContainer title="Lines" description="PO line items">
        <Table>
          <TableHead>
            <TableRow>
              {purchaseOrderLineColumns.map((label) => <TableHeader key={label}>{label}</TableHeader>)}
              {order.is_archive ? (
                <>
                  <TableHeader>
                    Original report cost
                    {!order.source_currency_known ? <div className="cds--type-helper-text-01">Currency not provided in source</div> : null}
                  </TableHeader>
                  <TableHeader>
                    Original report total
                    {!order.source_currency_known ? <div className="cds--type-helper-text-01">Currency not provided in source</div> : null}
                  </TableHeader>
                </>
              ) : null}
            </TableRow>
          </TableHead>
          <TableBody>
            {order.lines.map((line) => (
              <TableRow
                key={line.id}
                style={line.needs_sku ? { background: "var(--cds-highlight)" } : undefined}
              >
                <TableCell>{line.sku_id && line.our_ref ? <SkuLink id={line.sku_id} context={{ ids: order.lines.flatMap((row) => (row.sku_id ? [row.sku_id] : [])), label: order.po_number }}>{line.our_ref}</SkuLink> : (line.our_ref ?? "—")}</TableCell>
                <TableCell>{line.supplier_code ?? "—"}</TableCell>
                <TableCell>{line.description ?? line.name}</TableCell>
                <TableCell>{line.name}</TableCell>
                <TableCell>{displayFabric(line.fabric) ?? ""}</TableCell>
                <TableCell>{line.qty}</TableCell>
                <TableCell>{formatSourceAmount(line.factory_unit_amount, order, (value) => value)}</TableCell>
                <TableCell>{!order.source_amounts_known ? "Not provided in source" : line.unit_cost_zar ?? (order.is_archive ? "Not provided in source" : "—")}</TableCell>
                {order.is_archive ? (
                  <>
                    <TableCell>{sourceReportAmountText(line.source_cost)}</TableCell>
                    <TableCell>{sourceReportAmountText(line.source_total)}</TableCell>
                  </>
                ) : null}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </TableContainer>
      )}

      {order.bills.length > 0 ? (
        <TableContainer title="Landing bills" description="Factory, freight, and clearance">
          <Table>
            <TableHead>
              <TableRow>
                {landingBillColumns.map((label) => <TableHeader key={label}>{label}</TableHeader>)}
              </TableRow>
            </TableHead>
            <TableBody>
              {order.bills.map((bill, index) => (
                <TableRow key={`${bill.kind}-${index}`}>
                  <TableCell>{bill.kind}</TableCell>
                  <TableCell>{bill.invoice_number}</TableCell>
                  <TableCell>{formatCurrencyAmount(bill.amount, bill.currency)}</TableCell>
                  <TableCell>{bill.currency}</TableCell>
                  <TableCell>
                    {/* One Books bill per landing invoice: link it, or offer to capture it. */}
                    {bill.bill_id ? (
                      <Link href={`/bills/${bill.bill_id}`}>
                        {order.linked_bills?.find((link) => link.id === bill.bill_id)?.bill_number ?? "Open bill"}
                      </Link>
                    ) : canMutateBooks(user) && !order.is_archive ? (
                      <Link href={`/bills/new?po=${order.id}&landing=${bill.kind}`}>Create bill</Link>
                    ) : (
                      "—"
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </TableContainer>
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

      <Modal
        open={skuOpen}
        modalHeading="Create a SKU"
        primaryButtonText={actionLoading ? "Saving…" : "Create SKU"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!draftCurrent || actionLoading || !skuDraftValid}
        onRequestClose={() => setSkuOpen(false)}
        onRequestSubmit={() => void handleCreateSku()}
      >
        <Stack gap={4}>
          <TextInput
            id="line-sku-ref"
            labelText="Our ref"
            value={skuDraft.our_ref}
            onChange={(event) => setSkuDraft({ ...skuDraft, our_ref: event.target.value })}
          />
          <TextInput
            id="line-sku-barcode"
            labelText="Our barcode"
            helperText="Prefilled like a catalogue import. Change it if you have the real barcode."
            value={skuDraft.our_barcode}
            onChange={(event) => setSkuDraft({ ...skuDraft, our_barcode: event.target.value })}
          />
          <TextInput
            id="line-sku-name"
            labelText="Name"
            value={skuDraft.name}
            onChange={(event) => setSkuDraft({ ...skuDraft, name: event.target.value })}
          />
          <TextInput
            id="line-sku-design"
            labelText="Design"
            value={skuDraft.design}
            onChange={(event) => setSkuDraft({ ...skuDraft, design: event.target.value })}
          />
          {Object.keys(skuFieldErrors).length > 0 && (
            <InlineNotification kind="error" lowContrast hideCloseButton title="Check the highlighted fields" />
          )}
          <CategoryPicker
            idPrefix="line-sku"
            categories={categoryTree.data?.categories}
            value={{ categoryId: skuDraft.category_id, subcategoryId: skuDraft.subcategory_id }}
            onChange={({ categoryId, subcategoryId }) =>
              setSkuDraft({ ...skuDraft, category_id: categoryId, subcategory_id: subcategoryId })}
            invalidText={{
              category: skuFieldErrors.category_id ?? skuFieldErrors.category,
              subcategory: skuFieldErrors.subcategory_id,
            }}
          />
          <TextInput
            id="line-sku-colour"
            labelText="Colour name (optional)"
            helperText="What customers read, such as Oat. With the main material it makes the finish."
            maxLength={64}
            value={skuDraft.colour_name}
            invalid={!!skuFieldErrors.colour_name}
            invalidText={skuFieldErrors.colour_name}
            onChange={(event) => setSkuDraft({ ...skuDraft, colour_name: event.target.value })}
          />
          <MaterialPicker
            idPrefix="line-sku"
            materials={materialList.data}
            value={{ mainId: skuDraft.main_material_id, otherIds: skuDraft.other_material_ids }}
            onChange={({ mainId, otherIds }) =>
              setSkuDraft({ ...skuDraft, main_material_id: mainId, other_material_ids: otherIds })}
            invalidText={{ main: skuFieldErrors.main_material_id, others: skuFieldErrors.other_material_ids }}
          />
        </Stack>
      </Modal>

      <Modal
        open={landOpen}
        modalHeading="Land costs"
        primaryButtonText={actionLoading ? "Landing…" : "Land"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || actionLoading || !landValid}
        onRequestClose={() => setLandOpen(false)}
        onRequestSubmit={() => void handleLand()}
        size="lg"
      >
        <Stack gap={6}>
          {mixedForeignCurrencies ? (
            <InlineNotification
              kind="error"
              title="One exchange rate can only convert one foreign currency."
              subtitle="Check the currencies on the bills before landing."
              hideCloseButton
              lowContrast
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
          {renderBillSection("Factory", factoryBill, setFactoryBill, "factory")}
          {renderBillSection("Freight", freightBill, setFreightBill, "freight")}
          {renderBillSection("Clearance", clearanceBill, setClearanceBill, "clearance")}
        </Stack>
      </Modal>
    </Stack>
  );
}
