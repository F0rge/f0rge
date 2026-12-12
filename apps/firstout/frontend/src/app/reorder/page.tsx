"use client";

import { currentForWrite } from "@/lib/query-client";
import {
  Button,
  InlineNotification,
  Modal,
  Stack,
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
import { createWorkspaceTable, type WorkspaceField, type WorkspaceOption } from "@/components/record-workspace";
import { SkuLink } from "@/components/sku-link";
import { useAuth } from "@/lib/auth";
import { reorderExplanation } from "@/lib/reorder";

type EnteredAmounts = Record<string, { supplier_id: string; amount: string }>;
interface ReorderContext {
  ids: readonly string[];
  suppliers: readonly WorkspaceOption[];
}

const dash = (value: number | null) => (value === null ? "—" : String(value));
const NUMBERS: [keyof ReorderRow, string][] = [
  ["on_hand", "On hand"],
  ["on_order", "On order"],
  ["reorder_min", "Reorder min"],
  ["order_up_to", "Order up to"],
  ["min_order_qty", "Minimum order"],
  ["pack_multiple", "Pack multiple"],
  ["suggested_qty", "Suggested qty"],
  ["last_landed_cost_zar", "Last landed"],
];

const ReorderTable = createWorkspaceTable<ReorderRow, ReorderContext>({
  id: "reorder",
  title: "Reorder list",
  plural: "SKUs",
  singular: "SKU",
  source: { kind: "rows" },
  defaultSort: "our_ref",
  getRowId: (row) => row.sku_id,
  getRowLabel: (row) => row.our_ref,
  searchPlaceholder: "Search by reference, name or supplier",
  empty: { title: "Nothing to reorder", description: "No SKUs are below their reorder minimum." },
  fields: ({ suppliers }): WorkspaceField[] => [
    { key: "our_ref", label: "Our ref", type: "text" },
    { key: "name", label: "Name", type: "text" },
    {
      key: "preferred_supplier_name", label: "Preferred supplier", type: "enum", quick: true,
      allLabel: "All suppliers", options: suppliers,
    },
    ...NUMBERS.map(([key, label]): WorkspaceField => ({ key, label, type: "number" })),
  ],
  columns: [
    {
      key: "our_ref", label: "Our ref", sortable: true,
      render: (row, { ids }) => <SkuLink id={row.sku_id} context={{ ids, label: "Reorder" }}>{row.our_ref}</SkuLink>,
    },
    { key: "name", label: "Name", sortable: true, render: (row) => row.name },
    { key: "on_hand", label: "On hand", numeric: true, sortable: true, render: (row) => row.on_hand },
    { key: "on_order", label: "On order", numeric: true, sortable: true, render: (row) => row.on_order },
    { key: "reorder_min", label: "Reorder min", numeric: true, sortable: true, render: (row) => row.reorder_min },
    { key: "order_up_to", label: "Order up to", numeric: true, sortable: true, render: (row) => dash(row.order_up_to) },
    { key: "min_order_qty", label: "Minimum order", numeric: true, sortable: true, render: (row) => dash(row.min_order_qty) },
    { key: "pack_multiple", label: "Pack multiple", numeric: true, sortable: true, render: (row) => dash(row.pack_multiple) },
    {
      key: "suggested_qty", label: "Suggested qty", numeric: true, sortable: true,
      render: (row) => {
        const why = reorderExplanation(row);
        return (
          <>
            {row.suggested_qty}
            {why && <span className="cds--type-helper-text-01" style={{ display: "block" }}>{why}</span>}
          </>
        );
      },
    },
    {
      key: "preferred_supplier_name", label: "Preferred supplier", sortable: true,
      render: (row) => row.preferred_supplier_name?.trim() || "—",
    },
    {
      key: "last_landed_cost_zar", label: "Last landed", numeric: true, sortable: true,
      render: (row) => (row.last_landed_cost_zar ? formatZarAmount(row.last_landed_cost_zar) : "—"),
    },
  ],
});

/** The factory unit amounts the selected rows need before their draft POs can be created. */
function requiredAmounts(rows: readonly ReorderRow[], entered: EnteredAmounts) {
  return rows.flatMap((row) => {
    const supplierId = row.preferred_supplier_id;
    if (!row.requires_factory_unit_amount || !supplierId) return [];
    const price = entered[row.sku_id];
    const value = price?.supplier_id === supplierId ? price.amount : "";
    const invalidText = isPositiveDecimal(value)
      ? factoryPrecisionError(value)
      : "Enter a factory unit amount greater than zero.";
    return [{ row, supplierId, value, invalidText }];
  });
}

export default function ReorderPage() {
  const router = useRouter();
  const { user } = useAuth();
  const canRaise = canRaisePo(user);
  const [success, setSuccess] = useState<string | null>(null);
  const [createdPos, setCreatedPos] = useState<PurchaseOrderListItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  // The selection a "Create draft PO" click needs amounts or suppliers for.
  const [draft, setDraft] = useState<{ rows: ReorderRow[]; clear: () => void } | null>(null);
  const [enteredAmounts, setEnteredAmounts] = useState<EnteredAmounts>({});
  const [creating, setCreating] = useState(false);
  const client = useQueryClient();
  const reorderQuery = useQuery({ queryKey: ["reorder"], queryFn: listReorder, enabled: Boolean(user) });
  const rows = reorderQuery.data;
  const context = useMemo((): ReorderContext => {
    const names = [...new Set((rows ?? []).flatMap((row) => row.preferred_supplier_name?.trim() || []))].sort();
    return {
      ids: (rows ?? []).map((row) => row.sku_id),
      suppliers: names.map((name) => ({ value: name, label: name })),
    };
  }, [rows]);
  const draftAmounts = draft ? requiredAmounts(draft.rows, enteredAmounts) : [];
  const draftMissingSupplier = draft?.rows.some((row) => !row.preferred_supplier_id) ?? false;

  async function create(selected: readonly ReorderRow[], clear: () => void) {
    // A refresh can drop a selected SKU or change the supplier and required amount.
    if (!canRaise || creating || !selected.length || !currentForWrite(reorderQuery)) return;
    const amountsNeeded = requiredAmounts(selected, enteredAmounts);
    if (selected.some((row) => !row.preferred_supplier_id) || amountsNeeded.some(({ invalidText }) => invalidText)) return;
    setCreating(true);
    setError(null);
    setSuccess(null);
    setCreatedPos([]);
    try {
      const amounts = Object.fromEntries(
        amountsNeeded.map(({ row, supplierId, value }) => [
          row.sku_id,
          { supplier_id: supplierId, amount: value.trim() },
        ]),
      );
      const result = await createReorderDraftPo(selected.map(({ sku_id }) => sku_id), amounts);
      const poNumbers = result.purchase_orders.map((entry) => entry.po_number).join(", ");
      setSuccess(`Created draft PO${result.purchase_orders.length === 1 ? "" : "s"}: ${poNumbers}`);
      setCreatedPos(result.purchase_orders);
      clear();
      setDraft(null);
      setEnteredAmounts({});
      await client.invalidateQueries({ queryKey: ["reorder"] });
    } catch (err) {
      setDraft(null);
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

  return (
    <Stack gap={6}>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Reorder</h1>
          <p className="cds--type-body-01">
            SKUs below their reorder minimum. Suggestions bring stock back to Order up to (or the minimum),
            rounded to the preferred supplier&apos;s minimum order and pack size. Select SKUs to create draft
            purchase orders to their preferred suppliers.
          </p>
        </div>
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

      <ReorderTable
        context={context}
        rows={rows}
        loading={reorderQuery.isFetching}
        error={reorderQuery.error}
        onRetry={() => void reorderQuery.refetch()}
        selection={canRaise ? {
          renderActions: ({ rows: selected, clear }) => (
            <Button
              kind="ghost"
              size="sm"
              disabled={creating || !currentForWrite(reorderQuery)}
              onClick={() => {
                const needsInput = selected.some((row) => !row.preferred_supplier_id || row.requires_factory_unit_amount);
                if (needsInput) setDraft({ rows: selected, clear });
                else void create(selected, clear);
              }}
            >
              {creating ? "Creating…" : "Create draft PO"}
            </Button>
          ),
        } : undefined}
      />

      {draft && (
        <Modal
          open
          modalHeading="Create draft purchase orders"
          primaryButtonText={creating ? "Creating…" : "Create draft PO"}
          secondaryButtonText="Cancel"
          primaryButtonDisabled={
            creating || draftMissingSupplier || draftAmounts.some(({ invalidText }) => invalidText)
          }
          onRequestSubmit={() => void create(draft.rows, draft.clear)}
          onRequestClose={() => setDraft(null)}
        >
          <Stack gap={5}>
            {draftMissingSupplier ? (
              <InlineNotification
                kind="warning"
                title="Preferred supplier required"
                subtitle="Every selected SKU needs a preferred supplier before creating draft POs."
                hideCloseButton
                lowContrast
              />
            ) : null}
            {draftAmounts.length > 0 ? (
              <Stack gap={4}>
                <h2 className="cds--type-productive-heading-02">Factory unit amounts required</h2>
                <p>Enter the cost per unit in the supplier’s currency before creating these orders.</p>
                {draftAmounts.map(({ row, supplierId, value, invalidText }) => (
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
          </Stack>
        </Modal>
      )}
    </Stack>
  );
}
