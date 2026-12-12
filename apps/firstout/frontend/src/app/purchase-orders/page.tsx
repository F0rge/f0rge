"use client";

import { formatDate } from "@/lib/dates";
import { useQuery } from "@tanstack/react-query";
import { Suspense, useRef, useState } from "react";
import {
  Add,
  CheckmarkFilled,
  Delivery,
  Document,
  Purchase,
  WarningAltFilled,
} from "@carbon/icons-react";
import {
  Button,
  ClickableTile,
  InlineNotification,
  SkeletonText,
  Tag,
  Tile,
} from "@carbon/react";
import { usePathname, useRouter, useSearchParams } from "next/navigation";

import { PageLoading } from "@/components/page-loading";
import { PurchaseOrderComposer } from "@/components/purchase-orders/composer";
import {
  SelectedOrder,
  SelectedOrderLoading,
  statusPresentation,
} from "@/components/purchase-orders/selected-order";
import { createWorkspaceTable, type WorkspaceOption } from "@/components/record-workspace";
import styles from "@/components/purchase-orders/purchase-orders.module.css";
import {
  canRaisePo,
  listPurchaseOrders,
  PO_STATUS_LABELS,
  type PurchaseOrder,
  type PurchaseOrderListItem,
  type PurchaseOrderStatus,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { referenceQueries } from "@/lib/queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import { PREFILL_SKU_PARAM } from "@/lib/sku-panel";

const statuses: PurchaseOrderStatus[] = [
  "pending_approval",
  "rejected",
  "open",
  "on_water",
  "landed",
  "received",
];
const activeStatuses: PurchaseOrderStatus[] = [
  "pending_approval",
  "open",
  "on_water",
  "landed",
];

const PurchaseOrdersTable = createWorkspaceTable<
  PurchaseOrderListItem,
  { suppliers: readonly WorkspaceOption[] }
>({
  id: "purchase-orders",
  title: "Purchase orders",
  plural: "purchase orders",
  singular: "purchase order",
  source: { kind: "server", resource: "purchase-orders" },
  defaultSort: "-created_at",
  getRowId: (order) => order.id,
  getRowLabel: (order) => order.po_number,
  searchPlaceholder: "Search PO number, supplier or reference",
  empty: {
    title: "No purchase orders",
    description: "Create a purchase order to start ordering from a supplier.",
  },
  fields: ({ suppliers }) => [
    { key: "po_number", label: "Purchase order", type: "text" },
    {
      key: "status", label: "Status", type: "enum", quick: true, allLabel: "All orders",
      options: statuses.map((value) => ({ value, label: PO_STATUS_LABELS[value] })),
    },
    { key: "supplier_id", label: "Supplier", type: "enum", quick: true, allLabel: "All suppliers", options: suppliers },
    { key: "is_archive", label: "Imported history", type: "boolean", quick: true, allLabel: "All orders" },
    { key: "supplier_name", label: "Supplier name", type: "text" },
    { key: "supplier_ref", label: "Supplier reference", type: "text", nullable: true },
    { key: "line_count", label: "Lines", type: "number" },
    {
      key: "needs_sku_count", label: "Lines needing SKUs", type: "number", quick: true,
      allLabel: "All orders", quickLabels: { positive: "Needs SKUs", zero: "All SKUs matched" },
    },
    { key: "ordered_at", label: "Ordered", type: "date", nullable: true },
    { key: "on_water_at", label: "On water", type: "date", nullable: true },
    { key: "landed_at", label: "Landed", type: "date", nullable: true },
    { key: "received_at", label: "Received", type: "date", nullable: true },
    { key: "created_at", label: "Created", type: "date" },
    { key: "updated_at", label: "Updated", type: "date" },
  ],
  columns: [
    {
      key: "po_number", label: "Purchase order", sortable: true,
      // The row's open button (onRowOpen): plain content only.
      render: (order) => (
        <>
          {order.po_number}
          {(order.is_archive || order.supplier_ref) && (
            <span className={`cds--type-label-01 ${styles.meta}`}>
              {order.is_archive && (
                <>
                  Imported
                  <span className="firstout-sr-only"> history</span>
                </>
              )}
              {order.is_archive && order.supplier_ref && " · "}
              {order.supplier_ref && `Ref ${order.supplier_ref}`}
            </span>
          )}
        </>
      ),
    },
    { key: "supplier_name", label: "Supplier", sortable: true, render: (order) => order.supplier_name },
    {
      key: "status", label: "Status", sortable: true,
      render: (order) => (
        <>
          <Tag size="sm" type={statusPresentation(order.status).tag} className={styles.statusTag}>
            {PO_STATUS_LABELS[order.status]}
          </Tag>
          {!order.is_archive && order.needs_sku_count > 0 && (
            <span className={`cds--type-label-01 ${styles.meta} ${styles.warning}`}>
              <WarningAltFilled size={12} aria-hidden="true" />
              {order.needs_sku_count} need SKUs
            </span>
          )}
        </>
      ),
    },
    { key: "line_count", label: "Lines", numeric: true, sortable: true, render: (order) => order.line_count },
    {
      key: "ordered_at", label: "Ordered", sortable: true,
      render: (order) => <span className={styles.nowrap}>{formatDate(order.ordered_at || order.created_at)}</span>,
    },
  ],
});

type Counts = Record<
  "pending_approval" | "open" | "on_water" | "landed",
  number
>;
function OrderOverview({
  onFilter,
}: {
  onFilter: (status: PurchaseOrderStatus) => void;
}) {
  const countsQuery = useQuery({
    queryKey: ["purchase-orders", "counts"],
    queryFn: async (): Promise<Counts> => {
      const pages = await Promise.all(
        activeStatuses.map((status) =>
          listPurchaseOrders({ status, limit: 1 }),
        ),
      );
      return {
        pending_approval: pages[0].total,
        open: pages[1].total,
        on_water: pages[2].total,
        landed: pages[3].total,
      };
    },
  });
  const counts = countsQuery.data ?? null;
  const error = countsQuery.error
    ? countsQuery.error.message || "Could not load order totals."
    : null;
  const cards: {
    label: string;
    value: number | undefined;
    detail: string;
    status: PurchaseOrderStatus;
    icon: typeof Purchase;
  }[] = [
    {
      label: "Open orders",
      value: counts?.open,
      detail: "Open supplier orders",
      status: "open",
      icon: Purchase,
    },
    {
      label: "Pending approval",
      value: counts?.pending_approval,
      detail: "Orders with pending status",
      status: "pending_approval",
      icon: Document,
    },
    {
      label: "On water",
      value: counts?.on_water,
      detail: "Shipping stage",
      status: "on_water",
      icon: Delivery,
    },
    {
      label: "Landed",
      value: counts?.landed,
      detail: "Arrival stage",
      status: "landed",
      icon: CheckmarkFilled,
    },
  ];
  return (
    <div
      className={`firstout-loading-motion ${styles.stack}`}
    >
      {!counts && !error && (
        <span className="firstout-sr-only" role="status">
          Loading purchase order status totals…
        </span>
      )}
      {error && (
        <div className={styles.between}>
          <InlineNotification
            kind="warning"
            lowContrast
            title="Order totals unavailable"
            subtitle={error}
            hideCloseButton
          />
          <Button
            kind="ghost"
            size="sm"
            onClick={() => void countsQuery.refetch()}
          >
            Retry totals
          </Button>
        </div>
      )}
      <div className={styles.metrics} aria-busy={!counts && !error}>
        {cards.map((card) => {
          const content = (
            <div className={styles.smallStack}>
              <div className={styles.between}>
                <p className="cds--type-body-01">{card.label}</p>
                <span className="firstout-content-icon">
                  <card.icon size={20} />
                </span>
              </div>
              {error && !counts ? (
                <p className="cds--type-heading-05">—</p>
              ) : card.value == null ? (
                <SkeletonText heading width="40%" />
              ) : (
                <p className="cds--type-heading-05">
                  {card.value.toLocaleString("en-ZA")}
                </p>
              )}
              <p className="cds--type-label-01">{card.detail}</p>
            </div>
          );
          return (
            <div
              key={card.label}
              className={`firstout-section-accent firstout-tone-${statusPresentation(card.status).tone} ${styles.metric}`}
            >
              <ClickableTile
                role="button"
                aria-label={`Show ${PO_STATUS_LABELS[card.status].toLowerCase()} purchase orders`}
                onClick={() => onFilter(card.status)}
              >
                {content}
              </ClickableTile>
            </div>
          );
        })}
      </div>
      <p className="cds--type-helper-text-01">
        Status totals include imported history. Imported orders remain
        read-only.
      </p>
    </div>
  );
}

export default function PurchaseOrdersPage() {
  const { user, loading } = useAuth();
  if (loading)
    return (
      <PageLoading kind="status" label="Loading purchase orders…" />
    );
  if (!user) return null;
  return (
    <Suspense
      fallback={
        <PageLoading kind="status" label="Loading purchase orders…" />
      }
    >
      <PurchaseOrdersWorkspace
        key={workspaceIdentity(user)}
        canRaise={canRaisePo(user)}
      />
    </Suspense>
  );
}
function PurchaseOrdersWorkspace({ canRaise }: { canRaise: boolean }) {
  const router = useRouter();
  const pathname = usePathname();
  const searchParams = useSearchParams();
  const createRequested = searchParams.get("new") === "1";
  // The pane shows ?record= while that order is on the table's page, else the page's first
  // order, so a filter that hides the chosen order never leaves its pane on screen.
  // undefined: the page has not loaded yet.
  const [pageIds, setPageIds] = useState<readonly string[] | undefined>(undefined);
  const record = searchParams.get("record");
  const selectedId =
    pageIds === undefined
      ? (record ?? undefined)
      : record && pageIds.includes(record)
        ? record
        : (pageIds[0] ?? null);
  const [success, setSuccess] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  // The order just created: closing the composer selects it in the reset list.
  const createdId = useRef<string | null>(null);
  const suppliersQuery = useQuery(referenceQueries.suppliers);
  const navigate = (search: string) =>
    router.replace(search ? `${pathname}?${search}` : pathname, { scroll: false });
  function closeComposer() {
    setCreateOpen(false);
    const id = createdId.current;
    createdId.current = null;
    if (!createRequested && !id) return;
    const params = new URLSearchParams(searchParams.toString());
    params.delete("new");
    params.delete(PREFILL_SKU_PARAM);
    navigate(id ? PurchaseOrdersTable.search(params, { q: "", filters: [] }, id) : params.toString());
  }
  function created(order: PurchaseOrder) {
    setSuccess(
      order.status === "pending_approval"
        ? `Purchase order ${order.po_number} is waiting for owner approval.`
        : `Purchase order ${order.po_number} created.`,
    );
    createdId.current = order.id;
    // Reloads the list, and the status totals with it (both read the "purchase-orders" keys).
    setRefreshKey((key) => key + 1);
  }
  const select = (id: string) => {
    const params = new URLSearchParams(searchParams.toString());
    params.set("record", id);
    navigate(params.toString());
  };
  return (
    <div className={styles.stack}>
      <div className="firstout-page-header">
        <div className={styles.smallStack}>
          <h1 className="cds--type-heading-05">Purchase orders</h1>
          <p className="cds--type-body-01">
            Track supplier orders from approval to stock receipt.
          </p>
        </div>
        {canRaise && (
          <Button
            renderIcon={Add}
            onClick={() => {
              setSuccess(null);
              setCreateOpen(true);
            }}
          >
            New purchase order
          </Button>
        )}
      </div>
      {createRequested && !canRaise && (
        <InlineNotification
          kind="error"
          lowContrast
          title="Permission required"
          subtitle="You do not have permission to raise purchase orders."
          onCloseButtonClick={closeComposer}
        />
      )}
      {success && (
        <InlineNotification
          kind="success"
          lowContrast
          title="Created"
          subtitle={success}
          onCloseButtonClick={() => setSuccess(null)}
        />
      )}
      <OrderOverview
        onFilter={(status) =>
          navigate(PurchaseOrdersTable.search(searchParams, {
            q: "",
            match: "all",
            filters: [{ field: "status", operator: "eq", value: status }],
          }))
        }
      />
      <div className={styles.layout}>
        {/* .orderTable keeps the order table's row height, tag and link styles on the shared grid. */}
        <section className={`firstout-section-accent firstout-tone-info ${styles.orderTable}`}>
          <PurchaseOrdersTable
            refreshKey={refreshKey}
            context={{
              suppliers: (suppliersQuery.data ?? []).map((supplier) => ({ value: supplier.id, label: supplier.name })),
            }}
            activeId={selectedId}
            onRowOpen={(order) => select(order.id)}
            onPageItems={(orders) => setPageIds(orders.map((order) => order.id))}
          />
        </section>
        {selectedId ? (
          <SelectedOrder key={selectedId} id={selectedId} />
        ) : selectedId === undefined ? (
          <SelectedOrderLoading announce={false} />
        ) : (
          <Tile>
            <p className="cds--type-body-01">
              Select a purchase order to review its progress and available
              actions.
            </p>
          </Tile>
        )}
      </div>
      <PurchaseOrderComposer
        open={canRaise && (createOpen || createRequested)}
        onClose={closeComposer}
        onCreated={created}
        prefillSkuId={createRequested ? searchParams.get(PREFILL_SKU_PARAM) : null}
      />
    </div>
  );
}
