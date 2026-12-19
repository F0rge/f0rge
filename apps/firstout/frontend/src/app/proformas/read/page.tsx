"use client";

import { ErrorNotice } from "@/components/error-notice";
import {
  Button,
  Checkbox,
  ComboBox,
  FileUploaderDropContainer,
  FileUploaderItem,
  Select,
  SelectItem,
  Stack,
  TextArea,
  TextInput,
} from "@carbon/react";
import { useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";

import {
  ApiError,
  canMutateCatalogue,
  confirmProforma,
  createIntakeSku,
  createSupplier,
  extractProforma,
  suggestIntakeSku,
  type IntakeCharge,
  type ProformaReview,
  type SkuLabel,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useDocumentAction } from "@/components/document-page/document-page";
import { DocumentNotice, textFields } from "@/components/document-page/document-parts";
import { emptyLineSku, LineSkuModal, lineSkuPayload, type LineSkuDraft } from "@/components/document-page/line-sku-modal";
import { cardSaveFailure } from "@/lib/catalogue-editor";
import { queryKeys, referenceQueries } from "@/lib/queries";

type DraftLine = {
  supplier_code: string;
  description: string;
  qty: string;
  unit_price: string;
  sku_id: string;
  skip: boolean;
  match_reason: string;
  confidence: number | null;
  flags: string[];
};

const NO_SKUS: SkuLabel[] = [];

type SkuDraft = LineSkuDraft & { supplier_ref: string; latest_price: string };

const emptySku: SkuDraft = { ...emptyLineSku, supplier_ref: "", latest_price: "" };

/** The document's own details, as read and then corrected by hand. */
const emptyDetails = {
  number: "",
  date: "",
  currency: "ZAR",
  payment_terms: "",
  deposit: "",
  supplier_name: "",
  supplier_vat: "",
  supplier_address: "",
};

function linesFromReview(review: ProformaReview): DraftLine[] {
  return review.lines.map((line) => ({
    supplier_code: line.supplier_code ?? "",
    description: line.description,
    qty: line.qty_whole != null ? String(line.qty_whole) : line.qty,
    unit_price: line.net_unit_price,
    sku_id: line.match?.sku_id ?? "",
    skip: false,
    match_reason: line.match?.reason ?? "No SKU match yet.",
    confidence: line.match?.confidence ?? null,
    flags: line.flags.map((flag) => flag.message),
  }));
}

export default function ReadProformaPage() {
  const { user } = useAuth();
  const router = useRouter();
  const canMutate = canMutateCatalogue(user);
  const [file, setFile] = useState<File | null>(null);
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { busy: reading, run: runRead } = useDocumentAction(setError);
  const { busy: saving, run: runConfirm } = useDocumentAction(setError);
  const { busy: skuSaving, run: runSku } = useDocumentAction(setError);
  const [review, setReview] = useState<ProformaReview | null>(null);
  const [lines, setLines] = useState<DraftLine[]>([]);
  const [charges, setCharges] = useState<IntakeCharge[]>([]);
  const [details, setDetails] = useState(emptyDetails);
  const detail = textFields(details, (patch) => setDetails((current) => ({ ...current, ...patch })));
  const [createNewSupplier, setCreateNewSupplier] = useState(false);
  const [supplierId, setSupplierId] = useState("");
  const [hint, setHint] = useState("");
  const client = useQueryClient();
  // A failed load leaves the pickers empty, as before.
  const catalogue = useQuery({ ...referenceQueries.skuLabels(), enabled: canMutate && Boolean(review) }).data ?? NO_SKUS;
  const suppliers = useQuery({ ...referenceQueries.suppliers, enabled: canMutate && Boolean(review) }).data ?? [];
  const [skuOpen, setSkuOpen] = useState(false);
  const [skuLine, setSkuLine] = useState<number | null>(null);
  const [skuDraft, setSkuDraft] = useState<SkuDraft>(emptySku);
  const patchSku = (patch: Partial<SkuDraft>) => setSkuDraft((draft) => ({ ...draft, ...patch }));
  const skuText = textFields(skuDraft, patchSku);
  const [skuErrors, setSkuErrors] = useState<Record<string, string>>({});
  const [submitForApproval, setSubmitForApproval] = useState(false);
  const documentCurrency = details.currency.trim().toUpperCase();
  const selectedSupplier = suppliers.find((supplier) => supplier.id === supplierId);
  const supplierCurrency = selectedSupplier
    ? selectedSupplier.default_currency.trim().toUpperCase() || "USD"
    : null;
  const currencyMismatch =
    !createNewSupplier && supplierCurrency !== null && documentCurrency !== supplierCurrency;
  const keptWithoutSku = lines.some((line) => !line.skip && !line.sku_id);
  const canConfirm =
    review != null &&
    documentCurrency.length === 3 &&
    details.number.trim() &&
    details.date &&
    (createNewSupplier ? details.supplier_name.trim() : selectedSupplier && !currencyMismatch) &&
    lines.some((line) => !line.skip);

  useEffect(() => {
    return () => {
      if (previewUrl) {
        URL.revokeObjectURL(previewUrl);
      }
    };
  }, [previewUrl]);

  const skuItems = useMemo(
    () =>
      catalogue.map((sku) => ({
        id: sku.id,
        label: `${sku.our_ref} — ${sku.name}`,
      })),
    [catalogue],
  );

  function onFile(next: File) {
    setFile(next);
    setReview(null);
    setError(null);
    if (previewUrl) {
      URL.revokeObjectURL(previewUrl);
    }
    setPreviewUrl(URL.createObjectURL(next));
  }

  async function readDocument() {
    if (!file) {
      return;
    }
    await runRead("Could not read that document.", async () => {
      const result = await extractProforma(file);
      setReview(result);
      setLines(linesFromReview(result));
      setCharges(result.charges);
      setDetails({
        number: result.document_number,
        date: result.document_date ?? "",
        currency: result.currency || "ZAR",
        payment_terms: result.payment_terms ?? "",
        deposit: result.deposit ?? "",
        supplier_name: result.supplier.name,
        supplier_vat: result.supplier.vat_number ?? "",
        supplier_address: result.supplier.address ?? "",
      });
      setSupplierId(result.supplier.supplier_id ?? "");
      setCreateNewSupplier(result.supplier.supplier_id == null);
    });
  }

  function patchLine(index: number, patch: Partial<DraftLine>) {
    setLines((current) => current.map((line, i) => (i === index ? { ...line, ...patch } : line)));
  }

  const newSupplier = () => ({
    name: details.supplier_name.trim(),
    default_currency: documentCurrency,
    vat_number: details.supplier_vat.trim() || null,
    address: details.supplier_address.trim() || null,
  });

  async function saveNewSupplier() {
    if (!details.supplier_name.trim()) {
      setError("Type the supplier name before saving them.");
      return;
    }
    setError(null);
    try {
      const created = await createSupplier(newSupplier());
      const { id, name, default_currency, is_archived } = created;
      client.setQueryData(referenceQueries.suppliers.queryKey, (current = []) => [...current, { id, name, default_currency, is_archived }]);
      void client.invalidateQueries({ queryKey: ["suppliers"] });
      setSupplierId(created.id);
      setCreateNewSupplier(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not create that supplier.");
    }
  }

  async function openSku(index: number) {
    const line = lines[index];
    setSkuLine(index);
    setSkuOpen(true);
    await runSku("Could not suggest a SKU.", async () => {
      const suggestion = await suggestIntakeSku({
        description: line.description,
        supplier_code: line.supplier_code || null,
        unit_price: line.unit_price || null,
        currency: details.currency,
        hint: hint.trim() || null,
        supplier_id: supplierId || null,
      });
      setSkuDraft({
        ...emptySku,
        our_ref: suggestion.our_ref,
        our_barcode: suggestion.our_barcode,
        name: suggestion.name,
        design: suggestion.design,
        // The hint is matched to a managed category, never created; colour and material are chosen here.
        category_id: suggestion.category_id ?? "",
        supplier_ref: suggestion.supplier_ref ?? line.supplier_code,
        latest_price: suggestion.cost_price ?? line.unit_price,
      });
    }, {
      onError: () => setSkuDraft({
        ...emptySku,
        name: line.description,
        design: line.description,
        supplier_ref: line.supplier_code,
        latest_price: line.unit_price,
      }),
    });
  }

  async function saveSku() {
    if (skuLine == null) {
      return;
    }
    if (!supplierId) {
      setError("Save the supplier first, then create the SKU.");
      return;
    }
    setSkuErrors({});
    await runSku("Could not create that SKU.", async () => {
      const created = await createIntakeSku({
        ...lineSkuPayload(skuDraft),
        supplier_ref: skuDraft.supplier_ref.trim() || null,
        supplier_id: supplierId,
        supplier_sku: skuDraft.supplier_ref.trim() || null,
        latest_price: skuDraft.latest_price.trim() || null,
      });
      patchLine(skuLine, {
        sku_id: created.sku.id,
        match_reason: `New SKU ${created.sku.our_ref}.`,
        confidence: 1,
      });
      void client.invalidateQueries({ queryKey: queryKeys.skus });
      setSkuOpen(false);
    }, {
      onError: (err) => {
        const failure = cardSaveFailure(err);
        setSkuErrors(failure.fields);
        setError(err instanceof ApiError ? failure.message : "Could not create that SKU.");
      },
    });
  }

  async function confirm() {
    if (!file || !review || !canConfirm) {
      return;
    }
    await runConfirm("Could not save the purchase order.", async () => {
      const result = await confirmProforma(file, {
        supplier_id: createNewSupplier ? null : supplierId,
        create_supplier: createNewSupplier ? newSupplier() : null,
        document_number: details.number.trim(),
        document_date: details.date,
        currency: documentCurrency,
        payment_terms: details.payment_terms.trim() || null,
        deposit: details.deposit.trim() || null,
        vat_total: review.vat_total,
        total: review.total,
        charges: charges
          .filter((charge) => charge.description.trim())
          .map((charge) => ({ description: charge.description.trim(), amount: charge.amount })),
        lines: lines.map((line) => ({
          supplier_code: line.supplier_code || null,
          description: line.description,
          qty: Number(line.qty),
          unit_price: line.unit_price,
          sku_id: line.skip ? null : line.sku_id || null,
          skip: line.skip,
        })),
        submit_for_approval: submitForApproval,
      });
      router.push(`/purchase-orders/${result.purchase_order.id}`);
    }, { leaves: true });
  }

  if (!canMutate) {
    return (
      <DocumentNotice
        kind="warning"
        title="Buyers and owners"
        subtitle="Reading a proforma into a purchase order needs the same access as raising a purchase order."
      />
    );
  }

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Read a proforma</h1>
          <p className="cds--type-body-01">
            Nothing is saved until you confirm. Lines without a SKU stay on the order, and that order waits for approval until someone fills them in. A complete order is open unless you submit it for approval.
          </p>
        </div>
      </div>

      <ErrorNotice error={error} title="Check this" onClose={() => setError(null)} />

      <div
        style={{
          display: "grid",
          gridTemplateColumns: review ? "minmax(280px, 1fr) minmax(320px, 1.2fr)" : "1fr",
          gap: "1.5rem",
          alignItems: "start",
        }}
      >
        <Stack gap={4}>
          <FileUploaderDropContainer
            accept={[".pdf", ".png", ".jpg", ".jpeg"]}
            labelText="Drop a PDF or photo, or click to upload"
            onAddFiles={(_event, { addedFiles }) => {
              const added = addedFiles[0];
              if (added) {
                onFile(added);
              }
            }}
          />
          {file ? (
            <FileUploaderItem
              name={file.name}
              status="edit"
              onDelete={() => {
                setFile(null);
                setReview(null);
                if (previewUrl) {
                  URL.revokeObjectURL(previewUrl);
                }
                setPreviewUrl(null);
              }}
            />
          ) : null}
          <Button disabled={!file || reading} onClick={() => void readDocument()}>
            {reading ? "Reading…" : "Read document"}
          </Button>
          {previewUrl && file?.type.startsWith("image/") ? (
            <img alt="Uploaded proforma" src={previewUrl} style={{ maxWidth: "100%" }} />
          ) : null}
          {previewUrl && file && !file.type.startsWith("image/") ? (
            <iframe
              title="Proforma preview"
              src={previewUrl}
              style={{ width: "100%", height: "70vh", border: "1px solid #e0e0e0" }}
            />
          ) : null}
        </Stack>

        {review ? (
          <Stack gap={5}>
            <p className="cds--type-helper-text-01">
              Read with {review.usage.model}. {review.usage.total_tokens} tokens. Nothing is filed yet.
            </p>
            {review.flags.map((flag) => (
              <DocumentNotice
                key={flag.code}
                kind={flag.code === "duplicate_proforma" ? "error" : "warning"}
                title="Check this"
                subtitle={flag.message}
              />
            ))}

            <Select
              id="supplier-mode"
              labelText="Supplier"
              value={createNewSupplier ? "create" : "existing"}
              onChange={(event) => setCreateNewSupplier(event.target.value === "create")}
            >
              <SelectItem value="existing" text="Use an existing supplier" />
              <SelectItem value="create" text="Create a new supplier" />
            </Select>
            <p className="cds--type-helper-text-01">{review.supplier.reason}</p>
            {createNewSupplier ? (
              <Stack gap={3}>
                <TextInput
                  id="new-supplier-name"
                  labelText="Supplier name"
                  {...detail("supplier_name")}
                />
                <TextInput
                  id="new-supplier-vat"
                  labelText="VAT number"
                  {...detail("supplier_vat")}
                />
                <TextInput
                  id="new-supplier-address"
                  labelText="Address"
                  {...detail("supplier_address")}
                />
              </Stack>
            ) : (
              <Select
                id="existing-supplier"
                labelText="Matched supplier"
                value={supplierId}
                onChange={(event) => setSupplierId(event.target.value)}
              >
                <SelectItem value="" text="Choose a supplier" />
                {suppliers.map((row) => (
                  <SelectItem
                    key={row.id}
                    value={row.id}
                    text={`${row.name} (${row.default_currency || "USD"})`}
                  />
                ))}
              </Select>
            )}
            {createNewSupplier ? (
              <Button kind="tertiary" size="sm" onClick={() => void saveNewSupplier()}>
                Save supplier so you can add SKUs
              </Button>
            ) : null}

            <TextInput
              id="proforma-number"
              labelText="Proforma number"
              {...detail("number")}
            />
            <TextInput
              id="proforma-date"
              labelText="Date"
              type="date"
              {...detail("date")}
            />
            <TextInput
              id="proforma-currency"
              labelText="Currency"
              value={details.currency}
              onChange={(event) => setDetails((current) => ({ ...current, currency: event.target.value.toUpperCase() }))}
              invalid={documentCurrency.length !== 3}
              invalidText="Enter the three-letter currency code from the proforma."
            />
            {currencyMismatch && documentCurrency.length === 3 ? (
              <DocumentNotice
                kind="error"
                title={`Proforma currency ${documentCurrency} does not match supplier currency ${supplierCurrency}.`}
                subtitle="Check the proforma currency or choose a supplier that uses it."
              />
            ) : null}
            <TextInput
              id="payment-terms"
              labelText="Payment terms"
              {...detail("payment_terms")}
            />
            <TextInput
              id="deposit"
              labelText="Deposit"
              {...detail("deposit")}
            />

            <TextArea
              id="sku-hint"
              labelText="Plain-language hint for new SKUs"
              helperText="Optional. For example: these are all cushions, use category Soft Furnishings. You still confirm each SKU."
              value={hint}
              onChange={(event) => setHint(event.target.value)}
            />

            {lines.map((line, index) => {
              const field = textFields<DraftLine>(line, (patch) => patchLine(index, patch));
              return (
              <div key={`${line.supplier_code}-${index}`} style={{ borderTop: "1px solid #e0e0e0", paddingTop: "1rem" }}>
                <Stack gap={3}>
                  <strong>
                    Line {index + 1}
                    {line.confidence != null ? ` · ${Math.round(line.confidence * 100)}%` : ""}
                  </strong>
                  <p className="cds--type-helper-text-01">{line.match_reason}</p>
                  {line.flags.map((message) => (
                    <DocumentNotice
                      key={message}
                      kind="warning"
                      title="Line"
                      subtitle={message}
                    />
                  ))}
                  <TextInput
                    id={`desc-${index}`}
                    labelText="Description"
                    {...field("description")}
                  />
                  <TextInput
                    id={`code-${index}`}
                    labelText="Supplier code"
                    {...field("supplier_code")}
                  />
                  <TextInput
                    id={`qty-${index}`}
                    labelText="Quantity"
                    {...field("qty")}
                  />
                  <TextInput
                    id={`price-${index}`}
                    labelText="Unit price after discount"
                    {...field("unit_price")}
                  />
                  <ComboBox
                    id={`sku-${index}`}
                    titleText="Link to an existing SKU"
                    items={skuItems}
                    itemToString={(item) => item?.label ?? ""}
                    selectedItem={skuItems.find((item) => item.id === line.sku_id) ?? null}
                    onChange={({ selectedItem }) => {
                      if (selectedItem) {
                        patchLine(index, {
                          sku_id: selectedItem.id,
                          skip: false,
                          match_reason: "Linked by you.",
                          confidence: 1,
                        });
                      }
                    }}
                  />
                  <div style={{ display: "flex", gap: "0.5rem", flexWrap: "wrap" }}>
                    <Button kind="tertiary" size="sm" onClick={() => void openSku(index)} disabled={!supplierId}>
                      Create new SKU
                    </Button>
                    <Button
                      kind={line.skip ? "danger" : "ghost"}
                      size="sm"
                      onClick={() => patchLine(index, { skip: !line.skip })}
                    >
                      {line.skip ? "Skipped — put it back" : "Skip this line"}
                    </Button>
                  </div>
                </Stack>
              </div>
              );
            })}

            {charges.map((charge, index) => (
              <TextInput
                key={`${charge.description}-${index}`}
                id={`charge-${index}`}
                labelText={charge.description || "Other charge"}
                helperText="Shown for checking. Shipping is not a purchase-order line; it is added when the shipment is landed."
                value={charge.amount}
                onChange={(event) =>
                  setCharges((current) =>
                    current.map((row, i) => (i === index ? { ...row, amount: event.target.value } : row)),
                  )
                }
              />
            ))}
            <p className="cds--type-body-01">
              Document total {review.total ?? "not read"}. Lines, VAT and charges come to {review.computed_total}.
            </p>
            <Checkbox
              id="proforma-submit-for-approval"
              labelText="Submit for approval"
              helperText="The order waits for approval even when every line already has a SKU."
              checked={submitForApproval}
              onChange={(_, { checked }) => setSubmitForApproval(checked)}
            />
            <Button disabled={!canConfirm || saving} onClick={() => void confirm()}>
              {saving ? "Saving…" : "Confirm and create purchase order"}
            </Button>
            {keptWithoutSku ? (
              <p className="cds--type-helper-text-01">
                Lines without a SKU stay on the order. It will wait for approval so those SKUs can be filled in.
              </p>
            ) : null}
          </Stack>
        ) : null}
      </div>

      <LineSkuModal
        open={skuOpen}
        idPrefix="sku"
        busy={skuSaving}
        disabled={!supplierId}
        draft={skuDraft}
        patch={patchSku}
        errors={skuErrors}
        colourLabel="Colour name"
        colourHelp="What customers read, such as Oat."
        onClose={() => setSkuOpen(false)}
        onSubmit={() => void saveSku()}
      >
        <TextInput id="sku-supplier-code" labelText="Supplier code" {...skuText("supplier_ref")} />
        <TextInput id="sku-cost" labelText="Cost price on this document" {...skuText("latest_price")} />
      </LineSkuModal>
    </Stack>
  );
}
