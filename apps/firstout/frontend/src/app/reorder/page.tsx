"use client";

import { currentForWrite } from "@/lib/query-client";
import { PageLoading } from "@/components/page-loading";
import {
  Button,
  Checkbox,
  DataTable,
  InlineNotification,
  Pagination,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
  TextInput,
} from "@carbon/react";
import { useRouter } from "next/navigation";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo, useState } from "react";

import {
  ApiError,
  canRaisePo,
  createReorderDraftPo,
  formatZarAmount,
  listReorder,
  type PurchaseOrderListItem,
  type ReorderRow,
} from "@/lib/api";
import { factoryPrecisionError, isPositiveDecimal } from "@/components/purchase-orders/composer-state";
import { usePageError } from "@/hooks/use-page-error";
import { SkuLink } from "@/components/sku-link";
import { useAuth } from "@/lib/auth";
import { reorderExplanation } from "@/lib/reorder";

const TABLE_HEADERS = [
  { key: "select", header: "" },
  { key: "our_ref", header: "Our ref" },
  { key: "name", header: "Name" },
  { key: "on_hand", header: "On hand" },
  { key: "on_order", header: "On order" },
  { key: "reorder_min", header: "Reorder min" },
  { key: "order_up_to", header: "Order up to" },
  { key: "min_order_qty", header: "Minimum order" },
  { key: "pack_multiple", header: "Pack multiple" },
  { key: "suggested_qty", header: "Suggested qty" },
  { key: "preferred_supplier", header: "Preferred supplier" },
  { key: "last_landed", header: "Last landed" },
] as const;

type ReorderTableRow = {
  id: string;
  select: string;
  our_ref: string;
  name: string;
  on_hand: string;
  on_order: string;
  reorder_min: string;
  order_up_to: string;
  min_order_qty: string;
  pack_multiple: string;
  suggested_qty: string;
  preferred_supplier: string;
  last_landed: string;
};

export default function ReorderPage() {
  const router = useRouter();
  const { user } = useAuth();
  const canRaise = canRaisePo(user);
  const [success, setSuccess] = useState<string | null>(null);
  const [createdPos, setCreatedPos] = useState<PurchaseOrderListItem[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [enteredAmounts, setEnteredAmounts] = useState<
    Record<string, { supplier_id: string; amount: string }>
  >({});
  const [creating, setCreating] = useState(false);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(10);
  const client = useQueryClient();
  const reorderQuery = useQuery({ queryKey: ["reorder"], queryFn: listReorder, enabled: Boolean(user) });
  const rows = useMemo(() => reorderQuery.data ?? [], [reorderQuery.data]);
  const loading = reorderQuery.isPending;
  const { error, setError } = usePageError(reorderQuery.error, "Failed to load reorder list.");

  const rowById = useMemo(() => {
    const map: Record<string, ReorderRow> = {};
    for (const entry of rows) {
      map[entry.sku_id] = entry;
    }
    return map;
  }, [rows]);

  const allSelected = rows.length > 0 && rows.every((entry) => selectedIds.has(entry.sku_id));

  const selectedRows = rows.filter((entry) => selectedIds.has(entry.sku_id));
  const missingSupplier = selectedRows.some((entry) => !entry.preferred_supplier_id);
  const requiredAmounts = selectedRows.flatMap((row) => {
    const supplierId = row.preferred_supplier_id;
    if (!row.requires_factory_unit_amount || !supplierId) return [];

    const price = enteredAmounts[row.sku_id];
    const value = price?.supplier_id === supplierId ? price.amount : "";
    const invalidText = isPositiveDecimal(value)
      ? factoryPrecisionError(value)
      : "Enter a factory unit amount greater than zero.";
    return [{ row, supplierId, value, invalidText }];
  });
  const missingAmount = requiredAmounts.some(({ invalidText }) => Boolean(invalidText));
  // A refresh can drop a selected SKU or change the supplier and required amount.
  const createDisabled =
    !canRaise || selectedRows.length === 0 || missingSupplier || missingAmount ||
    creating || !currentForWrite(reorderQuery);

  const pagedRows = useMemo(() => {
    const start = (page - 1) * pageSize;
    return rows.slice(start, start + pageSize);
  }, [rows, page, pageSize]);

  const tableRows: ReorderTableRow[] = pagedRows.map((entry) => ({
    id: entry.sku_id,
    select: entry.sku_id,
    our_ref: entry.our_ref,
    name: entry.name,
    on_hand: String(entry.on_hand),
    on_order: String(entry.on_order),
    reorder_min: String(entry.reorder_min),
    order_up_to: entry.order_up_to === null ? "—" : String(entry.order_up_to),
    min_order_qty: entry.min_order_qty === null ? "—" : String(entry.min_order_qty),
    pack_multiple: entry.pack_multiple === null ? "—" : String(entry.pack_multiple),
    suggested_qty: String(entry.suggested_qty),
    preferred_supplier: entry.preferred_supplier_name?.trim() || "—",
    last_landed: entry.last_landed_cost_zar
      ? formatZarAmount(entry.last_landed_cost_zar)
      : "—",
  }));

  function toggleSelect(id: string) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) {
        next.delete(id);
      } else {
        next.add(id);
      }
      return next;
    });
  }

  function toggleSelectAll() {
    if (allSelected) {
      setSelectedIds(new Set());
      return;
    }
    setSelectedIds(new Set(rows.map((entry) => entry.sku_id)));
  }

  async function handleCreateDraftPo() {
    if (createDisabled) {
      return;
    }
    setCreating(true);
    setError(null);
    setSuccess(null);
    setCreatedPos([]);
    try {
      const amounts = Object.fromEntries(
        requiredAmounts.map(({ row, supplierId, value }) => [
          row.sku_id,
          { supplier_id: supplierId, amount: value.trim() },
        ]),
      );
      const result = await createReorderDraftPo(selectedRows.map(({ sku_id }) => sku_id), amounts);
      const poNumbers = result.purchase_orders.map((entry) => entry.po_number).join(", ");
      setSuccess(`Created draft PO${result.purchase_orders.length === 1 ? "" : "s"}: ${poNumbers}`);
      setCreatedPos(result.purchase_orders);
      setSelectedIds(new Set());
      setEnteredAmounts({});
      await client.invalidateQueries({ queryKey: ["reorder"] });
    } catch (err) {
      if (err instanceof ApiError) {
        setError(err.message);
        await client.invalidateQueries({ queryKey: ["reorder"] });
      } else {
        setError(err instanceof Error ? err.message : "Failed to create draft purchase orders.");
      }
    } finally {
      setCreating(false);
    }
  }

  const tableHeaders = canRaise
    ? TABLE_HEADERS
    : TABLE_HEADERS.filter((header) => header.key !== "select");

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Reorder</h1>
          <p className="cds--type-body-01">
            SKUs below their reorder minimum. Suggestions bring stock back to Order up to (or the minimum),
            rounded to the preferred supplier&apos;s minimum order and pack size. Create draft purchase orders to
            preferred suppliers.
          </p>
        </div>
        {canRaise ? (
          <Button disabled={createDisabled} onClick={() => void handleCreateDraftPo()}>
            {creating ? "Creating…" : "Create draft PO"}
          </Button>
        ) : null}
      </div>

      {success ? (
        <Stack gap={3}>
          <InlineNotification
            kind="success"
            title="Draft purchase orders created"
            subtitle={success}
            onCloseButtonClick={() => {
              setSuccess(null);
              setCreatedPos([]);
            }}
            lowContrast
          />
          {createdPos.length > 0 ? (
            <Button kind="ghost" onClick={() => router.push("/purchase-orders")}>
              View purchase orders
            </Button>
          ) : null}
        </Stack>
      ) : null}

      {error ? (
        <InlineNotification
          kind="error"
          title="Error"
          subtitle={error}
          onCloseButtonClick={() => setError(null)}
          lowContrast
        />
      ) : null}

      {canRaise && missingSupplier ? (
        <InlineNotification
          kind="warning"
          title="Preferred supplier required"
          subtitle="Every selected SKU needs a preferred supplier before creating draft POs."
          hideCloseButton
          lowContrast
        />
      ) : null}

      {canRaise && requiredAmounts.length > 0 ? (
        <Stack gap={4}>
          <h2 className="cds--type-productive-heading-02">Factory unit amounts required</h2>
          <p>Enter the cost per unit in the supplier’s currency before creating these orders.</p>
          {requiredAmounts.map(({ row, supplierId, value, invalidText }) => (
            <TextInput
              key={row.sku_id}
              id={`reorder-factory-unit-amount-${row.sku_id}`}
              labelText={`Factory unit amount for ${row.our_ref} (${row.preferred_supplier_name ?? "preferred supplier"})`}
              inputMode="decimal"
              required
              value={value}
              disabled={creating}
              invalid={value.trim() !== "" && Boolean(invalidText)}
              invalidText={invalidText}
              onChange={(event) => {
                const amount = event.target.value;
                setEnteredAmounts((previous) => ({
                  ...previous,
                  [row.sku_id]: { supplier_id: supplierId, amount },
                }));
              }}
            />
          ))}
        </Stack>
      ) : null}

      {loading ? (
        <PageLoading
          label="Loading reorder list…"
          title="Reorder list"
          description="SKUs below minimum stock with suggested order quantities"
          columns={tableHeaders.map(({ header }) => header)}
          pagination
        />
      ) : rows.length === 0 ? (
        <InlineNotification
          kind="info"
          title="Nothing to reorder"
          subtitle="No SKUs are below their reorder minimum."
          hideCloseButton
          lowContrast
        />
      ) : (
        <>
        <DataTable rows={tableRows} headers={[...tableHeaders]}>
          {({ rows: dataRows, headers, getTableProps, getHeaderProps, getRowProps }) => (
            <TableContainer
              title="Reorder list"
              description="SKUs below minimum stock with suggested order quantities"
            >
              <Table {...getTableProps()}>
                <TableHead>
                  <TableRow>
                    {headers.map((header) => (
                      <TableHeader {...getHeaderProps({ header })} key={header.key}>
                        {header.key === "select" && canRaise ? (
                          <Checkbox
                            id="reorder-select-all"
                            labelText="Select all"
                            hideLabel
                            checked={allSelected}
                            indeterminate={
                              !allSelected && rows.some((entry) => selectedIds.has(entry.sku_id))
                            }
                            onChange={() => toggleSelectAll()}
                          />
                        ) : (
                          header.header
                        )}
                      </TableHeader>
                    ))}
                  </TableRow>
                </TableHead>
                <TableBody>
                  {dataRows.map((row) => {
                    const entry = rowById[row.id];
                    return (
                      <TableRow {...getRowProps({ row })} key={row.id}>
                        {row.cells.map((cell) => {
                          if (cell.info.header === "select" && canRaise && entry) {
                            return (
                              <TableCell key={cell.id}>
                                <Checkbox
                                  id={`reorder-select-${entry.sku_id}`}
                                  labelText={`Select ${entry.our_ref}`}
                                  hideLabel
                                  checked={selectedIds.has(entry.sku_id)}
                                  onChange={() => toggleSelect(entry.sku_id)}
                                />
                              </TableCell>
                            );
                          }
                          if (cell.info.header === "suggested_qty" && entry) {
                            const why = reorderExplanation(entry);
                            return (
                              <TableCell key={cell.id} style={{ textAlign: "right" }}>
                                {cell.value}
                                {why && <span className="cds--type-helper-text-01" style={{ display: "block" }}>{why}</span>}
                              </TableCell>
                            );
                          }
                          if (
                            cell.info.header === "on_hand" ||
                            cell.info.header === "on_order" ||
                            cell.info.header === "reorder_min" ||
                            cell.info.header === "order_up_to" ||
                            cell.info.header === "min_order_qty" ||
                            cell.info.header === "pack_multiple" ||
                            cell.info.header === "last_landed"
                          ) {
                            return (
                              <TableCell key={cell.id} style={{ textAlign: "right" }}>
                                {cell.value}
                              </TableCell>
                            );
                          }
                          if (cell.info.header === "our_ref" && entry) {
                            return (
                              <TableCell key={cell.id}>
                                <SkuLink id={entry.sku_id} context={{ ids: rows.map((item) => item.sku_id), label: "Reorder" }}>{entry.our_ref}</SkuLink>
                              </TableCell>
                            );
                          }
                          if (cell.info.header === "select" && !canRaise) {
                            return <TableCell key={cell.id} />;
                          }
                          return <TableCell key={cell.id}>{cell.value}</TableCell>;
                        })}
                      </TableRow>
                    );
                  })}
                </TableBody>
              </Table>
            </TableContainer>
          )}
        </DataTable>
        <Pagination
          page={page}
          pageSize={pageSize}
          pageSizes={[10, 25, 50]}
          totalItems={rows.length}
          onChange={({ page: nextPage, pageSize: nextSize }) => {
            setPage(nextPage);
            setPageSize(nextSize);
          }}
        />
        </>
      )}
    </Stack>
  );
}
