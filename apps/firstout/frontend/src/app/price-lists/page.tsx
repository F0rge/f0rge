"use client";

import { Button, Checkbox, InlineNotification, Modal, NumberInput, Stack, TextInput } from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { RecordDetail, RecordDetails, RecordWorkspace, type RecordWorkspaceAdapter } from "@/components/record-workspace";
import {
  canMutateCatalogue, createPriceList, deletePriceListItem, formatPriceAmount,
  getPriceList, updatePriceList, upsertPriceListItem, type PriceList, type SkuLabel, type WorkspacePriceListRow,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { queryKeys, referenceQueries } from "@/lib/queries";
import { isCin7GeneratedPriceList } from "@/lib/price-lists";
import { workspaceIdentity } from "@/lib/record-workspace";
import { ServerSearchComboBox } from "@/components/server-search-combo-box";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { PriceListItems } from "./price-list-items";
import styles from "./price-lists.module.css";
import { usePageError } from "@/hooks/use-page-error";

type ListSettings = Pick<PriceList, "id" | "name" | "till_require_listed_price">;

function skuChoices(labels: SkuLabel[]) {
  return labels.map((sku) => ({ id: sku.id, label: `${sku.our_ref} — ${sku.name}` }));
}

function priceListDetail(id: string | undefined) {
  return { queryKey: [...queryKeys.priceLists, id], queryFn: () => getPriceList(id!), enabled: Boolean(id), staleTime: 30_000 };
}

function SelectedPrices({ id }: { id: string }) {
  const list = useQuery(priceListDetail(id));
  if (!list.data) return <p role="status">{list.error?.message ?? "Loading prices…"}</p>;
  return <PriceListItems list={list.data} />;
}

export default function PriceListsPage() {
  const { user } = useAuth();
  return <PriceListsContent key={workspaceIdentity(user)} />;
}

function PriceListsContent() {
  const { user } = useAuth();
  const canMutate = canMutateCatalogue(user);
  const [refreshKey, setRefreshKey] = useState(0);
  const [createOpen, setCreateOpen] = useState(false);
  const [createName, setCreateName] = useState("");
  const [createRequirePrice, setCreateRequirePrice] = useState(false);
  const [editing, setEditing] = useState<ListSettings | null>(null);
  const [detailName, setDetailName] = useState("");
  const [detailRequirePrice, setDetailRequirePrice] = useState(false);
  const [skuId, setSkuId] = useState("");
  const [skuSearch, setSkuSearch] = useState("");
  const settledSearch = useDebouncedValue(skuSearch.trim());
  const [unitExVat, setUnitExVat] = useState<number | "">("");
  const [saving, setSaving] = useState(false);
  const [itemBusy, setItemBusy] = useState(false);
  const editingId = editing?.id;

  const client = useQueryClient();
  const skusQuery = useQuery({
    ...referenceQueries.skuLabels({ q: settledSearch, limit: 25 }),
    select: skuChoices,
    enabled: Boolean(editingId && canMutate),
  });
  const searchSettled = settledSearch === skuSearch.trim();
  const skus = searchSettled ? (skusQuery.data ?? []) : [];
  const detail = useQuery(priceListDetail(editingId));
  const priceCurrent = canMutate && currentForWrite(detail) && detail.data?.is_archived === false;
  const settingsCurrent = priceCurrent && detail.data?.name === editing?.name &&
    detail.data?.till_require_listed_price === editing?.till_require_listed_price;
  const canUpsert = priceCurrent && currentForWrite(skusQuery) && skus.some((sku) => sku.id === skuId) &&
    typeof unitExVat === "number" && unitExVat > 0;
  const denied = isAccessDenied(detail.error);
  // A product load failure only matters inside the editor that needs the products.
  const { error, setError } = usePageError(editing ? detail.error ?? skusQuery.error : null, "Could not load products.");

  const adapter: RecordWorkspaceAdapter<WorkspacePriceListRow> = {
    resource: "price-lists", title: "Price lists", singular: "price list", breadcrumb: "Products",
    description: "Review customer price overrides and maintain SKU prices.",
    lifecycle: { activeLabel: "Active", archivedLabel: "Archived" }, defaultSort: "name",
    columns: [
      { key: "name", label: "Price list", render: (item) => item.name, sortable: true },
      { key: "item_count", label: "Prices", render: (item) => item.item_count, numeric: true, sortable: false },
    ],
    filters: [{ key: "name", label: "Name", type: "text" }],
    actions: canMutate ? [{ key: "archive", label: "Archive" }, { key: "restore", label: "Restore" }, { key: "delete", label: "Delete", danger: true }] : [],
    getTitle: (item) => item.name, getSubtitle: (item) => `${item.item_count} SKU prices · ex VAT`,
    canEdit: (item) => canMutate && !item.is_archived,
  };

  function openEdit(item: ListSettings) {
    setEditing(item); setDetailName(item.name); setDetailRequirePrice(item.till_require_listed_price === true); setSkuId(""); setSkuSearch(""); setUnitExVat(""); setError(null);
  }

  function acceptUpdate(item: PriceList) {
    client.setQueryData([...queryKeys.priceLists, item.id], item);
    setEditing(item); setRefreshKey((value) => value + 1);
    void client.invalidateQueries({ queryKey: queryKeys.priceLists });
  }

  async function handleCreate() {
    if (!createName.trim()) return;
    setSaving(true); setError(null);
    try {
      await createPriceList({ name: createName.trim(), till_require_listed_price: createRequirePrice });
      setCreateOpen(false); setCreateName(""); setCreateRequirePrice(false); setRefreshKey((value) => value + 1);
      void client.invalidateQueries({ queryKey: queryKeys.priceLists });
    } catch (err) { setError(err instanceof Error ? err.message : "Could not create price list."); }
    finally { setSaving(false); }
  }

  async function handleSaveSettings() {
    if (!editing || !settingsCurrent || !detailName.trim()) return;
    setSaving(true); setError(null);
    try {
      const updated = await updatePriceList(editing.id, {
        name: detailName.trim(),
        ...(detailRequirePrice !== (editing.till_require_listed_price === true)
          ? { till_require_listed_price: detailRequirePrice }
          : {}),
      });
      acceptUpdate(updated);
      setDetailName(updated.name);
      setDetailRequirePrice(updated.till_require_listed_price === true);
    } catch (err) { setError(err instanceof Error ? err.message : "Could not save price list settings."); }
    finally { setSaving(false); }
  }

  async function handleUpsertItem() {
    if (!editing || !canUpsert || typeof unitExVat !== "number") return;
    setItemBusy(true); setError(null);
    try {
      acceptUpdate(await upsertPriceListItem(editing.id, { sku_id: skuId, unit_ex_vat: formatPriceAmount(unitExVat) }));
      setSkuId(""); setSkuSearch(""); setUnitExVat("");
    } catch (err) { setError(err instanceof Error ? err.message : "Could not save price."); }
    finally { setItemBusy(false); }
  }

  async function handleDeleteItem(skuIdToRemove: string) {
    if (!editing || !priceCurrent) return;
    setItemBusy(true); setError(null);
    try { acceptUpdate(await deletePriceListItem(editing.id, skuIdToRemove)); }
    catch (err) { setError(err instanceof Error ? err.message : "Could not remove price."); }
    finally { setItemBusy(false); }
  }

  const busy = saving || itemBusy;
  return <Stack gap={6}>
    {error && !createOpen && !editing && <InlineNotification kind="error" title="Price list action failed" subtitle={error} onCloseButtonClick={() => setError(null)} lowContrast />}
    <RecordWorkspace adapter={adapter} refreshKey={refreshKey}
      onCreate={canMutate ? () => { setError(null); setCreateOpen(true); } : undefined}
      onEdit={canMutate ? openEdit : undefined}
      renderDetails={(item) => <Stack gap={5}>
        <RecordDetails><RecordDetail label="Status">{item.is_archived ? "Archived" : "Active"}</RecordDetail><RecordDetail label="Prices">{item.item_count}</RecordDetail><RecordDetail label="VAT basis">Prices exclude VAT</RecordDetail></RecordDetails>
        <p className="cds--type-body-01">A list you create overrides the customer&apos;s classification. Cin7 lists do not.</p>
        {item.till_require_listed_price && <p className="cds--type-body-01">At the till, each item must have a price on this list.</p>}
        <SelectedPrices id={item.id} />
      </Stack>}
    />
    <Modal open={createOpen} modalHeading="New price list"
      primaryButtonText={saving ? "Creating…" : "Create"} secondaryButtonText="Cancel"
      primaryButtonDisabled={saving || !createName.trim()}
      onRequestClose={() => { if (!saving) setCreateOpen(false); }} onRequestSubmit={() => void handleCreate()}>
      <Stack gap={5}>{error && <InlineNotification kind="error" title="Could not create price list" subtitle={error} hideCloseButton lowContrast />}
        <TextInput id="create-price-list-name" labelText="Name" value={createName} disabled={saving} onChange={(event) => setCreateName(event.target.value)} required />
        <Checkbox id="create-price-list-required" labelText="Require a listed price at the till"
          checked={createRequirePrice} disabled={saving} onChange={(_, { checked }) => setCreateRequirePrice(checked)} />
      </Stack>
    </Modal>
    <Modal open={editing !== null} modalHeading={editing && !denied ? `Edit ${editing.name}` : "Edit price list"} passiveModal
      onRequestClose={() => { if (!busy) setEditing(null); }} size="lg">
      {denied && <InlineNotification kind="error" title="Could not load price list" subtitle={detail.error?.message} hideCloseButton lowContrast />}
      {editing && !denied && <Stack gap={6}>
        {error && <InlineNotification kind="error" title="Could not save price list" subtitle={error} hideCloseButton lowContrast />}
        <TextInput id="price-list-rename" labelText="Name" value={detailName} disabled={busy} onChange={(event) => setDetailName(event.target.value)} />
        {!isCin7GeneratedPriceList(editing.name) && (
          <Checkbox id="price-list-required" labelText="Require a listed price at the till"
            checked={detailRequirePrice} disabled={busy} onChange={(_, { checked }) => setDetailRequirePrice(checked)} />
        )}
        <div className={styles.editorActions}><Button kind="secondary"
          disabled={busy || !settingsCurrent || !detailName.trim() || (detailName.trim() === editing.name && detailRequirePrice === (editing.till_require_listed_price === true))}
          onClick={() => void handleSaveSettings()}>{saving ? "Saving…" : "Save settings"}</Button></div>
        {priceCurrent && !settingsCurrent && <p role="status">The list settings changed. Close and reopen the editor to use the current settings.</p>}
        {detail.data ? <PriceListItems list={detail.data} busy={busy || !priceCurrent} onRemove={(id) => void handleDeleteItem(id)} /> :
          !detail.error && <p role="status">Loading prices…</p>}
        <h3 className="cds--type-heading-compact-01">Add or update price</h3>
        <ServerSearchComboBox id="price-list-sku" titleText="SKU" placeholder="Search by reference or name…"
          items={skus} selectedId={isAccessDenied(skusQuery.error) ? "" : skuId}
          onSearch={setSkuSearch} onSelect={(item) => setSkuId(item?.id ?? "")} disabled={busy} />
        <NumberInput id="price-list-unit-ex-vat" label="Unit ex VAT (ZAR)" min={0} step={0.01} allowEmpty value={unitExVat}
          onChange={(_, { value }) => setUnitExVat(value === "" ? "" : Number(value))} disabled={busy} />
        <Button disabled={busy || !canUpsert} onClick={() => void handleUpsertItem()}>{itemBusy ? "Saving…" : "Add / update price"}</Button>
        <Button kind="tertiary" disabled={busy} onClick={() => setEditing(null)}>Done</Button>
      </Stack>}
    </Modal>
  </Stack>;
}
