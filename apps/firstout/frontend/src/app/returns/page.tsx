"use client";

import { formatDate } from "@/lib/dates";
import { ErrorNotice } from "@/components/error-notice";
import { PageLoading } from "@/components/page-loading";
import { createWorkspaceTable, type WorkspaceOption } from "@/components/record-workspace";
import { ServerSearchComboBox } from "@/components/server-search-combo-box";
import {
  Button,
  Modal,
  NumberInput,
  Select,
  SelectItem,
  Stack,
  Tag,
  TextArea,
} from "@carbon/react";
import { DocumentExport } from "@carbon/icons-react";
import { useRouter, useSearchParams } from "next/navigation";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Suspense, useEffect, useMemo, useRef, useState } from "react";

import {
  ApiError,
  RETURN_DISPOSITION_LABELS,
  RETURN_REASON_LABELS,
  RETURN_REASONS,
  canMutateReturns,
  cancelReturn,
  completeReturn,
  createReturn,
  getInvoice,
  isActiveLocation,
  listInvoices,
  type Invoice,
  type InvoiceLine,
  type InvoiceListItem,
  type Location,
  type StockReturnDisposition,
  type StockReturnListItem,
  type StockReturnReason,
  type StockReturnStatus,
} from "@/lib/api";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { usePageError } from "@/hooks/use-page-error";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { downloadCsv } from "@/lib/csv";
import { readWorkspaceQuery } from "@/lib/record-workspace";
import { queryWorkspace } from "@/lib/record-workspace-api";

const DEFAULT_SORT = "-created_at";
const COLUMN_LABELS = ["Return ID", "Original sale", "Location", "Status", "Date", "Action"];
const STATUSES: StockReturnStatus[] = ["draft", "completed", "cancelled"];

type InvoiceOption = {
  id: string;
  label: string;
};

function invoiceToOption(invoice: InvoiceListItem): InvoiceOption {
  return {
    id: invoice.id,
    label: `${invoice.invoice_number} — ${invoice.customer_name}`,
  };
}

function statusLabel(status: StockReturnStatus): string {
  if (status === "draft") {
    return "Pending inspection";
  }
  if (status === "completed") {
    return "Completed";
  }
  return "Cancelled";
}

function statusTagType(status: StockReturnStatus): "blue" | "green" | "gray" {
  if (status === "draft") {
    return "blue";
  }
  if (status === "completed") {
    return "green";
  }
  return "gray";
}

interface ReturnsContext {
  locations: readonly WorkspaceOption[];
  canMutate: boolean;
  /** The return an action is running on. */
  busyId: string | null;
  complete: (id: string) => void;
  cancel: (id: string) => void;
  viewCreditNote: () => void;
}

const ReturnsTable = createWorkspaceTable<StockReturnListItem, ReturnsContext>({
  id: "returns",
  title: "Returns",
  plural: "returns",
  singular: "return",
  source: { kind: "server", resource: "returns" },
  defaultSort: DEFAULT_SORT,
  getRowId: (entry) => entry.id,
  getRowLabel: (entry) => entry.return_number,
  searchPlaceholder: "Search by return or invoice number",
  empty: { title: "No returns", description: "No returns have been recorded yet." },
  fields: ({ locations }) => [
    { key: "return_number", label: "Return ID", type: "text" },
    { key: "invoice_number", label: "Original sale", type: "text" },
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All statuses",
      options: STATUSES.map((value) => ({ value, label: statusLabel(value) })),
    },
    {
      key: "reason", label: "Reason", type: "enum", quick: true, allLabel: "All reasons",
      options: RETURN_REASONS.map((value) => ({ value, label: RETURN_REASON_LABELS[value] })),
    },
    { key: "location_id", label: "Location", type: "enum", quick: true, allLabel: "All locations", options: locations },
    {
      key: "disposition", label: "Disposition", type: "enum",
      options: Object.entries(RETURN_DISPOSITION_LABELS).map(([value, label]) => ({ value, label })),
    },
    { key: "location_name", label: "Location name", type: "text" },
    { key: "created_at", label: "Date", type: "date" },
    { key: "updated_at", label: "Updated", type: "date" },
  ],
  columns: [
    {
      key: "return_number", label: "Return ID", sortable: true,
      render: (entry) => (
        <>
          <div className="cds--type-body-compact-01">{entry.return_number}</div>
          <div className="firstout-muted-text">{RETURN_REASON_LABELS[entry.reason]}</div>
        </>
      ),
    },
    { key: "invoice_number", label: "Original sale", sortable: true, render: (entry) => entry.invoice_number },
    { key: "location_name", label: "Location", sortable: true, render: (entry) => entry.location_name },
    {
      key: "status", label: "Status", sortable: true,
      render: (entry) => <Tag type={statusTagType(entry.status)}>{statusLabel(entry.status)}</Tag>,
    },
    { key: "created_at", label: "Date", sortable: true, render: (entry) => formatDate(entry.created_at) },
    {
      key: "actions", label: "Action",
      render: (entry, { canMutate, busyId, complete, cancel, viewCreditNote }, { current }) =>
        entry.status === "draft" && canMutate ? (
          <Stack gap={3} orientation="horizontal">
            <Button kind="ghost" size="sm" disabled={!current || busyId === entry.id} onClick={() => complete(entry.id)}>
              {busyId === entry.id ? "Processing…" : "Process"}
            </Button>
            <Button kind="ghost" size="sm" disabled={!current || busyId === entry.id} onClick={() => cancel(entry.id)}>
              Cancel
            </Button>
          </Stack>
        ) : entry.status === "completed" && entry.credit_note_id ? (
          <Button kind="ghost" size="sm" onClick={viewCreditNote}>View CN</Button>
        ) : "—",
    },
  ],
});

function defaultLocationId(locations: Location[]): string {
  const bedfordview = locations.find((entry) => entry.name.toLowerCase() === "bedfordview");
  return bedfordview?.id ?? locations[0]?.id ?? "";
}

function isStockedInvoiceLine(line: InvoiceLine): boolean {
  return Boolean(line.sku_id && !line.till_no_stock_required);
}

function ReturnsPageContent() {
  const router = useRouter();
  const searchParams = useSearchParams();
  const { user } = useAuth();
  const canMutate = canMutateReturns(user);
  const [createOpen, setCreateOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [actionId, setActionId] = useState<string | null>(null);
  const [invoiceId, setInvoiceId] = useState("");
  const [invoiceQuery, setInvoiceQuery] = useState("");
  const debouncedInvoiceQuery = useDebouncedValue(invoiceQuery);
  const [selectedInvoice, setSelectedInvoice] = useState<Invoice | null>(null);
  // null until staff pick one: the default return location.
  const [locationChoice, setLocationId] = useState<string | null>(null);
  const [reason, setReason] = useState<StockReturnReason | "">("");
  const [disposition, setDisposition] = useState<StockReturnDisposition>("write_off");
  const [notes, setNotes] = useState("");
  const [lineQtys, setLineQtys] = useState<Record<string, number | "">>({});
  const [invoiceLoading, setInvoiceLoading] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  const [exporting, setExporting] = useState(false);
  const invoicePrefillConsumed = useRef(false);

  // The location filter and the new return form.
  const locationsQuery = useQuery({ ...referenceQueries.locations, enabled: Boolean(user) });
  const locations = useMemo(() => (locationsQuery.data ?? []).filter(isActiveLocation), [locationsQuery.data]);
  const locationId = locationChoice ?? defaultLocationId(locations);

  const invoiceOptionsQuery = useQuery({
    queryKey: ["returns", "invoice-options", debouncedInvoiceQuery],
    queryFn: () => listInvoices({ limit: 25, q: debouncedInvoiceQuery || undefined }),
    enabled: createOpen && canMutate,
    placeholderData: keepPreviousData,
  });
  const invoiceOptions = useMemo(
    () => (invoiceOptionsQuery.data?.items ?? []).map(invoiceToOption),
    [invoiceOptionsQuery.data],
  );

  const { error, setError } = usePageError(locationsQuery.error, "Failed to load locations.");
  const loadReturns = () => setRefreshKey((key) => key + 1);

  useEffect(() => {
    const prefilled = searchParams.get("invoice");
    if (!prefilled || !canMutate || invoicePrefillConsumed.current) {
      return;
    }
    invoicePrefillConsumed.current = true;
    setInvoiceId(prefilled);
    setCreateOpen(true);
    const next = new URLSearchParams(searchParams.toString());
    next.delete("invoice");
    const qs = next.toString();
    router.replace(qs ? `/returns?${qs}` : "/returns");
  }, [canMutate, searchParams, router]);

  useEffect(() => {
    if (!invoiceId) {
      setSelectedInvoice(null);
      setLineQtys({});
      return;
    }
    let cancelled = false;
    setInvoiceLoading(true);
    getInvoice(invoiceId)
      .then((invoice) => {
        if (cancelled) {
          return;
        }
        setSelectedInvoice(invoice);
        const qtys: Record<string, number | ""> = {};
        for (const line of invoice.lines) {
          qtys[line.id] = 0;
        }
        setLineQtys(qtys);
        if (!invoice.lines.some(isStockedInvoiceLine)) {
          setDisposition("write_off");
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setError(err instanceof Error ? err.message : "Failed to load invoice.");
          setSelectedInvoice(null);
          setLineQtys({});
        }
      })
      .finally(() => {
        if (!cancelled) {
          setInvoiceLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [invoiceId, setError]);

  const selectedLines = useMemo(() => {
    if (!selectedInvoice) {
      return [];
    }
    return selectedInvoice.lines
      .map((line) => {
        const qty = lineQtys[line.id];
        if (typeof qty !== "number" || qty <= 0) {
          return null;
        }
        const payload: { invoice_line_id: string; sku_id?: string; qty: number } = {
          invoice_line_id: line.id,
          qty,
        };
        if (line.sku_id) {
          payload.sku_id = line.sku_id;
        }
        return payload;
      })
      .filter((line): line is NonNullable<typeof line> => line !== null);
  }, [selectedInvoice, lineQtys]);

  const invoiceLines = selectedInvoice?.lines ?? [];
  const linesForDisposition = selectedLines.length > 0
    ? invoiceLines.filter((line) => Number(lineQtys[line.id]) > 0)
    : invoiceLines;
  const canRestock = linesForDisposition.some(isStockedInvoiceLine) &&
    (selectedLines.length === 0 ||
      linesForDisposition.every((line) => Boolean(line.sku_id || line.till_no_stock_required)));
  const hasService = linesForDisposition.some((line) => line.till_no_stock_required);
  const formValid = Boolean(
    invoiceId && locationId && reason && selectedLines.length > 0 &&
      (disposition === "write_off" || canRestock),
  );

  function resetCreateForm() {
    setError(null);
    setInvoiceId("");
    setInvoiceQuery("");
    setSelectedInvoice(null);
    setLineQtys({});
    setReason("");
    setDisposition("write_off");
    setNotes("");
    setLocationId(null);
  }

  async function handleCreate() {
    if (!formValid || !reason) {
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await createReturn({
        invoice_id: invoiceId,
        location_id: locationId,
        reason,
        disposition,
        notes: notes.trim() || undefined,
        lines: selectedLines,
      });
      setCreateOpen(false);
      resetCreateForm();
      await loadReturns();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to create return.");
    } finally {
      setSaving(false);
    }
  }

  async function handleComplete(returnId: string) {
    setActionId(returnId);
    setError(null);
    try {
      await completeReturn(returnId);
      await loadReturns();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to process return.");
    } finally {
      setActionId(null);
    }
  }

  async function handleCancel(returnId: string) {
    setActionId(returnId);
    setError(null);
    try {
      await cancelReturn(returnId);
      await loadReturns();
    } catch (err) {
      if (err instanceof ApiError) {
        setError(err.message);
      } else {
        setError(err instanceof Error ? err.message : "Failed to cancel return.");
      }
    } finally {
      setActionId(null);
    }
  }

  /** Every return the table's search and filters match, in its order. */
  async function exportList() {
    setExporting(true);
    setError(null);
    try {
      const query = readWorkspaceQuery(searchParams, DEFAULT_SORT, "returns");
      const returns: StockReturnListItem[] = [];
      // ponytail: pages of 100 until the total; a server-side CSV export if returns grow large.
      for (let offset = 0; ; offset += 100) {
        const page = await queryWorkspace<StockReturnListItem>("returns", { ...query, limit: 100, offset });
        returns.push(...page.items);
        if (!page.items.length || returns.length >= page.total) break;
      }
      downloadCsv(
        "firstout-returns.csv",
        ["Return ID", "Original Sale", "Customer", "Status", "Date", "Location"],
        returns.map((entry) => [
          entry.return_number,
          entry.invoice_number,
          "",
          statusLabel(entry.status),
          formatDate(entry.created_at),
          entry.location_name,
        ]),
      );
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to export returns.");
    } finally {
      setExporting(false);
    }
  }

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Returns &amp; RMA</h1>
          <p className="cds--type-body-01">
            Process customer returns from till sales or invoices.
          </p>
        </div>
        <div className="firstout-catalogue-actions">
          <Button
            kind="secondary"
            renderIcon={DocumentExport}
            disabled={exporting}
            onClick={() => void exportList()}
          >
            {exporting ? "Exporting…" : "Export List"}
          </Button>
          {canMutate ? (
            <Button
              onClick={() => {
                resetCreateForm();
                setCreateOpen(true);
              }}
            >
              New Return
            </Button>
          ) : null}
        </div>
      </div>

      <ErrorNotice error={error} onClose={() => setError(null)} />

      <ReturnsTable
        refreshKey={refreshKey}
        context={{
          locations: (locationsQuery.data ?? []).map((location) => ({ value: location.id, label: location.name })),
          canMutate,
          busyId: actionId,
          complete: (id) => void handleComplete(id),
          cancel: (id) => void handleCancel(id),
          viewCreditNote: () => router.push("/credit-notes"),
        }}
      />

      <Modal
        open={createOpen}
        modalHeading="New Return"
        primaryButtonText={saving ? "Creating…" : "Create return"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={saving || !formValid || invoiceLoading}
        onRequestClose={() => setCreateOpen(false)}
        onRequestSubmit={() => void handleCreate()}
      >
        <Stack gap={5}>
          <ServerSearchComboBox
            id="return-invoice"
            titleText="Invoice"
            placeholder="Search invoice number or customer…"
            items={invoiceOptions}
            selectedId={invoiceId}
            onSearch={setInvoiceQuery}
            onSelect={(option) => setInvoiceId(option?.id ?? "")}
          />
          <Select
            id="return-location"
            labelText="Location"
            value={locationId}
            onChange={(event) => setLocationId(event.target.value)}
            helperText={locations.length === 0 ? "No active locations available" : undefined}
          >
            <SelectItem value="" text="Select a location" />
            {locations.map((entry) => (
              <SelectItem key={entry.id} value={entry.id} text={entry.name} />
            ))}
          </Select>
          <Select
            id="return-reason"
            labelText="Reason"
            value={reason}
            onChange={(event) => setReason(event.target.value as StockReturnReason | "")}
          >
            <SelectItem value="" text="Select a reason" />
            {RETURN_REASONS.map((entry) => (
              <SelectItem key={entry} value={entry} text={RETURN_REASON_LABELS[entry]} />
            ))}
          </Select>
          <Select
            id="return-disposition"
            labelText="Disposition"
            value={disposition}
            onChange={(event) =>
              setDisposition(event.target.value as StockReturnDisposition)
            }
            invalid={Boolean(selectedInvoice && disposition === "restock" && !canRestock)}
            invalidText="Choose Write off or change the selected return quantities."
            helperText={selectedInvoice && (
              canRestock
                ? hasService ? "Service charges are credited without changing stock." : undefined
                : "Restock requires a stocked SKU in the return."
            )}
          >
            <SelectItem
              value="restock"
              text={RETURN_DISPOSITION_LABELS.restock}
              disabled={!canRestock}
            />
            <SelectItem value="write_off" text={RETURN_DISPOSITION_LABELS.write_off} />
          </Select>
          {invoiceLoading ? (
            <p className="cds--type-body-01">Loading invoice lines…</p>
          ) : selectedInvoice ? (
            <Stack gap={4}>
              <p className="cds--type-label-01">Return quantities</p>
              {selectedInvoice.lines.map((line) => (
                <NumberInput
                  key={line.id}
                  id={`return-line-${line.id}`}
                  label={`${line.description} (max ${line.qty})`}
                  helperText={line.till_no_stock_required ? "Service charge. Credit only." : undefined}
                  min={0}
                  max={line.qty}
                  step={1}
                  value={lineQtys[line.id] ?? 0}
                  onChange={(_event, { value }) => {
                    setLineQtys((current) => ({
                      ...current,
                      [line.id]: value === "" ? "" : Number(value),
                    }));
                  }}
                />
              ))}
            </Stack>
          ) : null}
          <TextArea
            id="return-notes"
            labelText="Notes (optional)"
            value={notes}
            onChange={(event) => setNotes(event.target.value)}
            rows={3}
          />
        </Stack>
      </Modal>
    </Stack>
  );
}

function ReturnsLoading({ route = false }: { route?: boolean }) {
  const table = (
    <PageLoading
      label="Loading returns…"
      title="Returns"
      description="Customer returns and RMA requests"
      columns={COLUMN_LABELS}
      pagination
    />
  );
  return route ? (
    <Stack gap={6}>
      <div>
        <h1 className="cds--type-productive-heading-04">Returns &amp; RMA</h1>
        <p className="cds--type-body-01">Process customer returns from till sales or invoices.</p>
      </div>
      {table}
    </Stack>
  ) : table;
}

export default function ReturnsPage() {
  return (
    <Suspense fallback={<ReturnsLoading route />}>
      <ReturnsPageContent />
    </Suspense>
  );
}
