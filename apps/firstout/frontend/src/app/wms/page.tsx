"use client";

import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { currentForWrite, getCurrentQueryData, isAccessDenied } from "@/lib/query-client";
import { LoadingField, LoadingRegion } from "@/components/page-loading";
import {
  Button,
  ContentSwitcher,
  InlineNotification,
  Link,
  Select,
  SelectItem,
  Stack,
  Switch,
  TextInput,
} from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useState, useSyncExternalStore } from "react";

import { BinSelect, LocationBinFields } from "@/components/bin-select";
import { WmsLocationBar } from "@/components/wms-location-bar";
import { WmsScanField } from "@/components/wms-scan-field";
import { useLocationBins } from "@/hooks/use-location-bins";
import {
  ApiError,
  canReceive,
  canTransfer,
  canMutateDeliveries,
  canMutatePicks,
  completeStocktake,
  completeDelivery,
  completePick,
  confirmPick,
  createTransfer,
  dispatchTransfer,
  downloadTransferPdf,
  getSkuByBarcode,
  getPurchaseOrder,
  isActiveLocation,
  listInventoryLevels,
  listPurchaseOrders,
  listStocktakes,
  listTransfers,
  loadDelivery,
  lookupStocktakeBarcode,
  listDeliveries,
  listPicks,
  packDelivery,
  patchStocktakeLine,
  receivePurchaseOrder,
  receiveTransfer,
  startStocktake,
  type DeliveryListItem,
  type Location,
  type PurchaseOrderListItem,
  type Stocktake,
  type StocktakeLine,
  type Transfer,
  updateDeliveryTracking,
} from "@/lib/api";
import type { PickDocument } from "@/lib/picks";
import { optionalMovementBinId } from "@/lib/bin-helpers";
import { formatExpectedCartons } from "@/lib/carton-helpers";
import { useAuth } from "@/lib/auth";
import { usePageError } from "@/hooks/use-page-error";
import { useDebouncedValue } from "@/hooks/use-debounced-value";
import { queryKeys, referenceQueries } from "@/lib/queries";
import { formatQuantity, isQuantity, QUANTITY_STEP, quantityError } from "@/lib/quantity";
import {
  getWmsMobileViewportServerSnapshot,
  getWmsMobileViewportSnapshot,
  subscribeWmsMobileViewport,
} from "@/lib/viewport";
import { useWmsFloorLocation } from "@/lib/wms-location";

type WmsTab = "receive" | "count" | "transfer" | "pick" | "pack" | "deliver";

const TAB_INDEX: Record<WmsTab, number> = {
  receive: 0,
  count: 1,
  transfer: 2,
  pick: 3,
  pack: 4,
  deliver: 5,
};

const INDEX_TAB: WmsTab[] = ["receive", "count", "transfer", "pick", "pack", "deliver"];
const stocktakeKey = ["stocktakes", "in-progress"] as const;

function useScannedSku(barcode: string) {
  const code = barcode.trim();
  const settled = useDebouncedValue(code);
  const queryKey = [...queryKeys.skus, "barcode", settled];
  const lookup = useQuery({
    queryKey,
    queryFn: () => getSkuByBarcode(settled),
    enabled: Boolean(settled) && settled === code,
  });
  return {
    queryKey,
    current: settled === code && currentForWrite(lookup),
    sku: settled === code ? lookup.data : undefined,
    error: settled === code ? lookup.error : null,
  };
}

function parsePositiveInt(value: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) {
    return null;
  }
  const parsed = Number(trimmed);
  if (!Number.isInteger(parsed) || parsed < 0) {
    return null;
  }
  return parsed;
}

function WmsDesktopInterstitial() {
  return (
    <div className="firstout-wms-interstitial">
      <Stack gap={6}>
        <div>
          <h1 className="cds--type-productive-heading-04">Warehouse</h1>
            <p className="cds--type-body-01">
            The warehouse console is built for your phone on the shop floor. Open this page on a
            mobile device to receive, count, transfer, pick, pack, and deliver with the camera
            scanner.
          </p>
        </div>
        <InlineNotification
          kind="info"
          title="Use this on your phone"
          subtitle="Floor work is easier with the scanner and bottom tabs on a narrow screen."
          hideCloseButton
          lowContrast
        />
        <Link href="/receive">Go to Receive (desktop)</Link>
      </Stack>
    </div>
  );
}

export default function WmsPage() {
  const mobile = useSyncExternalStore(
    subscribeWmsMobileViewport,
    getWmsMobileViewportSnapshot,
    getWmsMobileViewportServerSnapshot,
  );

  if (!mobile) {
    return <WmsDesktopInterstitial />;
  }

  return <WmsMobileConsole />;
}

const loadingFieldsByTab: Record<WmsTab, readonly string[]> = {
  receive: ["Scan piece", "Landed purchase order"],
  count: ["Scan SKU", "Counted qty"],
  transfer: ["Scan piece", "Quantity", "From location", "To location"],
  pick: ["Scan SKU"],
  pack: ["Scan into delivery", "Carton count (optional)"],
  deliver: ["Tracking number", "Carrier"],
};

function WmsMobileConsole() {
  const { user } = useAuth();
  const signedIn = Boolean(user);
  const canRecv = canReceive(user);
  const canXfer = canTransfer(user);
  const canPick = canMutatePicks(user);
  const canDlv = canMutateDeliveries(user);

  const client = useQueryClient();
  const [tab, setTab] = useState<WmsTab>("receive");
  const [success, setSuccess] = useState<string | null>(null);
  const locationsQuery = useQuery({ ...referenceQueries.locations, enabled: signedIn });
  const settings = useQuery({ ...referenceQueries.settings, enabled: signedIn });
  const orders = useQuery({
    queryKey: ["purchase-orders", "landed"],
    queryFn: () => listPurchaseOrders({ status: "landed", limit: 100 }),
    enabled: signedIn && tab === "receive" && canRecv,
  });
  const count = useQuery({
    queryKey: stocktakeKey,
    queryFn: async () => (await listStocktakes({ status: "in_progress", limit: 1 }))[0] ?? null,
    enabled: signedIn && tab === "count" && canRecv,
  });
  const picks = useQuery({
    queryKey: [...queryKeys.picks, "wms", "open-sales-orders"],
    queryFn: () => listPicks("sales_order", { excludeStatus: ["cancelled", "staged"] }),
    enabled: signedIn && tab === "pick",
  });
  const pack = useQuery({
    queryKey: ["deliveries", "wms", "draft"],
    queryFn: async () => (await listDeliveries({ status: "draft", limit: 50 })).items,
    enabled: signedIn && tab === "pack",
  });
  const deliver = useQuery({
    queryKey: ["deliveries", "wms", "packed-and-loaded"],
    queryFn: async () => {
      const [packed, loaded] = await Promise.all([
        listDeliveries({ status: "packed", limit: 50 }),
        listDeliveries({ status: "loaded", limit: 50 }),
      ]);
      return [...packed.items, ...loaded.items];
    },
    enabled: signedIn && tab === "deliver",
  });
  const required = [locationsQuery, settings, orders, count, picks, pack, deliver].filter((query) => query.isEnabled);
  const current = signedIn && required.every(currentForWrite);
  const denied = required.some((query) => isAccessDenied(query.error));
  const retry = () => Promise.all(required.filter((query) => !currentForWrite(query)).map((query) => query.refetch()));
  const loading = required.some((query) => query.isLoading);
  const failure = required.find((query) => query.error)?.error ?? null;
  const { error, setError } = usePageError(failure, "Failed to load warehouse data.");
  const locations = useMemo(() => locationsQuery.data?.filter(isActiveLocation) ?? [], [locationsQuery.data]);
  const landedOrders = orders.data?.items.filter((entry) => !entry.is_archive) ?? [];

  function clearFeedback() {
    setError(null);
    setSuccess(null);
  }

  const { floor, locationId, setLocationId } = useWmsFloorLocation(
    locations,
    settings.data?.default_receive_location_id,
  );

  return (
    <div className="firstout-wms">
      {floor && !denied ? (
        <WmsLocationBar floor={floor} locationId={locationId} onChange={setLocationId} />
      ) : null}

      <div className="firstout-wms-content">
        <Stack gap={6}>
          <div>
            <h1 className="cds--type-productive-heading-04">Warehouse</h1>
            <p className="cds--type-body-01">
              Scan-first receive, count, transfer, pick, pack, and deliver. Destination stock
              updates only after receive.
            </p>
          </div>

          {success && !denied ? (
            <InlineNotification
              kind="success"
              title="Done"
              subtitle={success}
              onCloseButtonClick={() => setSuccess(null)}
              lowContrast
            />
          ) : null}

          {error ? (
            <>
              <InlineNotification
                kind="error"
                title="Error"
                subtitle={error}
                onCloseButtonClick={() => setError(null)}
                lowContrast
              />
              {!current && !loading && <Button kind="ghost" size="sm" onClick={() => void retry()}>Retry</Button>}
            </>
          ) : null}

          <fieldset disabled={!current} aria-label="Warehouse actions" style={{ border: 0, padding: 0, margin: 0, minWidth: 0 }}>
            {denied || !signedIn ? null : loading ? (
              <LoadingRegion label={`Loading warehouse ${tab}…`}>
                <Stack gap={5}>
                  {loadingFieldsByTab[tab].map((field) => <LoadingField key={field} label={field} />)}
                  <LoadingField width="8rem" height="3rem" />
                </Stack>
              </LoadingRegion>
            ) : tab === "receive" ? (
              <ReceiveTab
                canMutate={canRecv}
                locationId={locationId}
                landedOrders={landedOrders}
                locations={locations}
                onError={setError}
                onSuccess={setSuccess}
                onReceived={async () => { await orders.refetch(); }}
              />
            ) : tab === "count" ? (
              <CountTab
                key={count.data?.id ?? "new"}
                canMutate={canRecv}
                floorLocationId={locationId}
                stocktake={count.data ?? null}
                onError={setError}
                onSuccess={setSuccess}
                onStocktakeChange={(value) => client.setQueryData(stocktakeKey, value)}
                onReload={async () => { await count.refetch(); }}
              />
            ) : tab === "transfer" ? (
              <TransferTab
                canMutate={canXfer}
                floorLocationId={locationId}
                locations={locations}
                onError={setError}
                onSuccess={setSuccess}
                onTransferred={() => client.invalidateQueries({ queryKey: queryKeys.inventory })}
              />
            ) : tab === "pick" ? (
              <PickTab picks={picks.data ?? []} reload={picks.refetch} canMutate={current && canPick} onError={setError} onSuccess={setSuccess} />
            ) : tab === "pack" ? (
              <PackTab deliveries={pack.data ?? []} reload={pack.refetch} canMutate={current && canDlv} onError={setError} onSuccess={setSuccess} />
            ) : (
              <DeliverTab deliveries={deliver.data ?? []} reload={deliver.refetch} canMutate={current && canDlv} onError={setError} onSuccess={setSuccess} />
            )}
          </fieldset>
        </Stack>
      </div>

      <div className="firstout-wms-switcher">
        <ContentSwitcher
          selectedIndex={TAB_INDEX[tab]}
          size="lg"
          onChange={(event) => {
            const index = event.index ?? 0;
            setTab(INDEX_TAB[index] ?? "receive");
            clearFeedback();
          }}
        >
          <Switch name="receive" text="Receive" />
          <Switch name="count" text="Count" />
          <Switch name="transfer" text="Transfer" />
          <Switch name="pick" text="Pick" />
          <Switch name="pack" text="Pack" />
          <Switch name="deliver" text="Deliver" />
        </ContentSwitcher>
      </div>
    </div>
  );
}

type ReceiveTabProps = {
  canMutate: boolean;
  locationId: string;
  locations: Location[];
  landedOrders: PurchaseOrderListItem[];
  onError: (message: string) => void;
  onSuccess: (message: string) => void;
  onReceived: () => Promise<void>;
};

function ReceiveTab({
  canMutate,
  locationId,
  locations,
  landedOrders,
  onError,
  onSuccess,
  onReceived,
}: ReceiveTabProps) {
  const [poId, setPoId] = useState("");
  const [binId, setBinId] = useState("");
  const [barcode, setBarcode] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const order = useQuery({
    queryKey: ["purchase-orders", "detail", poId],
    queryFn: () => getPurchaseOrder(poId),
    enabled: Boolean(poId),
  });
  const selectedPoDetail = order.data;
  const { activeBins, defaultBinId, current: binsCurrent } = useLocationBins(locationId);

  useEffect(() => {
    setBinId(defaultBinId);
  }, [locationId, defaultBinId]);

  const selectedPoSummary = landedOrders.find((entry) => entry.id === poId);
  const poLine = selectedPoDetail?.lines.find((line) => line.our_barcode && line.our_barcode === barcode.trim());
  const lookup = useScannedSku(poLine ? "" : barcode);
  const matchedSku = poLine ?? lookup.sku;

  const formValid = currentForWrite(order) && selectedPoDetail?.status === "landed" && (!binId || binsCurrent) && Boolean(selectedPoSummary && !selectedPoSummary.is_archive && locationId);

  if (!canMutate) {
    return (
      <InlineNotification
        kind="warning"
        title="Read only"
        subtitle="Receive requires owner or warehouse role. Use the desktop Receive page (/receive) when you have access."
        hideCloseButton
        lowContrast
      />
    );
  }

  async function handleReceive() {
    if (!formValid) {
      return;
    }
    setSubmitting(true);
    onError("");
    try {
      await receivePurchaseOrder({
        purchase_order_id: poId,
        location_id: locationId,
        bin_id: optionalMovementBinId(binId, defaultBinId),
      });
      const po = landedOrders.find((entry) => entry.id === poId);
      const location = locations.find((entry) => entry.id === locationId);
      onSuccess(
        `Received ${po?.po_number ?? "PO"} into ${location?.name ?? "location"}.`,
      );
      setPoId("");
      setBinId("");
      setBarcode("");
      await onReceived();
    } catch (err) {
      if (err instanceof ApiError && (err.status === 403 || err.status === 409)) {
        onError(err.message);
      } else {
        onError(err instanceof Error ? err.message : "Failed to receive purchase order.");
      }
    } finally {
      setSubmitting(false);
    }
  }

  const standingLocation = locations.find((entry) => entry.id === locationId);

  return (
    <Stack gap={5}>
      <WmsScanField
        id="wms-receive-barcode"
        labelText="Scan piece"
        placeholder="Scan or type our barcode"
        helperText="Scan the piece coming in, then choose the landed PO."
        value={barcode}
        disabled={!locationId}
        onChange={setBarcode}
      />
      {standingLocation ? (
        <p className="cds--type-label-01 firstout-muted-text">
          Receiving into <strong>{standingLocation.name}</strong> (change at top)
        </p>
      ) : null}
      <Select
        id="wms-receive-po"
        labelText="Landed purchase order"
        value={poId}
        onChange={(event) => {
          setPoId(event.target.value);
        }}
      >
        <SelectItem value="" text="Select a landed PO" />
        {landedOrders.map((entry) => (
          <SelectItem
            key={entry.id}
            value={entry.id}
            text={`${entry.po_number} — ${entry.supplier_name}`}
          />
        ))}
      </Select>
      {order.error && <InlineNotification kind="error" title="Could not load purchase order" subtitle={order.error.message} hideCloseButton lowContrast />}
      {selectedPoDetail ? (
        <p className="cds--type-body-01">{formatExpectedCartons(selectedPoDetail)}</p>
      ) : null}
      {landedOrders.length === 0 ? (
        <InlineNotification
          kind="info"
          title="No landed POs"
          subtitle="Land a purchase order before receiving."
          hideCloseButton
          lowContrast
        />
      ) : null}
      <LocationBinFields
        idPrefix="wms-receive"
        locationId={locationId}
        bins={activeBins}
        value={binId}
        onChange={setBinId}
        includeScan
      />
      {barcode.trim() && matchedSku && poLine ? (
        <div className="firstout-wms-line-card">
          <p className="cds--type-body-01">
            <strong>{matchedSku.our_ref}</strong> — {matchedSku.name}
          </p>
          <p className="cds--type-label-01 firstout-muted-text">
            On PO: qty {formatQuantity(poLine.qty)}
          </p>
        </div>
      ) : null}
      {barcode.trim() && matchedSku && selectedPoSummary && !poLine ? (
        <InlineNotification
          kind="warning"
          title="Not on PO"
          subtitle={`${matchedSku.our_ref} is not on the selected purchase order.`}
          hideCloseButton
          lowContrast
        />
      ) : null}
      {lookup.error && <InlineNotification kind="error" title="Barcode lookup failed" subtitle={lookup.error.message} hideCloseButton lowContrast />}
      {barcode.trim() && lookup.sku === null && !matchedSku ? (
        <InlineNotification
          kind="warning"
          title="Unknown barcode"
          subtitle="No catalogue SKU matches that our barcode."
          hideCloseButton
          lowContrast
        />
      ) : null}
      <Button
        size="lg"
        disabled={submitting || !formValid}
        onClick={() => void handleReceive()}
      >
        {submitting ? "Receiving…" : "Receive"}
      </Button>
      <Link href="/receive">Full receive page</Link>
    </Stack>
  );
}

type CountTabProps = {
  canMutate: boolean;
  floorLocationId: string;
  stocktake: Stocktake | null;
  onError: (message: string) => void;
  onSuccess: (message: string) => void;
  onStocktakeChange: (stocktake: Stocktake | null) => void;
  onReload: () => Promise<void>;
};

function CountTab({
  canMutate,
  floorLocationId,
  stocktake,
  onError,
  onSuccess,
  onStocktakeChange,
  onReload,
}: CountTabProps) {
  const client = useQueryClient();
  const { confirm, confirmation } = useActionConfirmation();
  const [starting, setStarting] = useState(false);
  const [barcode, setBarcode] = useState("");
  const [activeLine, setActiveLine] = useState<StocktakeLine | null>(null);
  const [countQty, setCountQty] = useState("1");
  const [lookingUp, setLookingUp] = useState(false);
  const [saving, setSaving] = useState(false);
  const [completing, setCompleting] = useState(false);
  const numericCountQty = countQty.trim() === "" ? "" : Number(countQty);
  const countError = quantityError(numericCountQty, "nonnegative");

  if (!canMutate) {
    return (
      <InlineNotification
        kind="warning"
        title="Read only"
        subtitle="Stocktake counting requires owner or warehouse role. Use the desktop Stocktakes page (/stocktakes) when you have access."
        hideCloseButton
        lowContrast
      />
    );
  }

  async function handleStart() {
    if (!floorLocationId) {
      return;
    }
    setStarting(true);
    onError("");
    try {
      const created = await startStocktake({ location_id: floorLocationId });
      onStocktakeChange(created);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        onError(err.message);
        await onReload();
      } else {
        onError(err instanceof Error ? err.message : "Failed to start stocktake.");
      }
    } finally {
      setStarting(false);
    }
  }

  async function handleLookup(scannedCode?: string) {
    if (!stocktake) {
      return;
    }
    const trimmed = (scannedCode ?? barcode).trim();
    if (!trimmed) {
      return;
    }
    setLookingUp(true);
    onError("");
    try {
      const line = await lookupStocktakeBarcode(stocktake.id, { barcode: trimmed });
      setBarcode("");
      setActiveLine(line);
      const nextQty =
        line.counted_qty !== null && line.counted_qty !== undefined
          ? line.counted_qty + 1
          : 1;
      setCountQty(formatQuantity(nextQty));
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        onError(err.message || "No line matches that barcode.");
      } else {
        onError(err instanceof Error ? err.message : "Barcode lookup failed.");
      }
    } finally {
      setLookingUp(false);
    }
  }

  async function handleSaveCount() {
    if (!stocktake || !activeLine) {
      return;
    }
    if (!isQuantity(numericCountQty, "nonnegative")) {
      onError(countError ?? "Enter a valid counted quantity.");
      return;
    }
    setSaving(true);
    onError("");
    try {
      const updated = await patchStocktakeLine(stocktake.id, activeLine.id, {
        counted_qty: numericCountQty,
      });
      setActiveLine(updated);
      onSuccess(`Counted ${updated.our_ref}: ${formatQuantity(numericCountQty)}`);
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to save count.");
    } finally {
      setSaving(false);
    }
  }

  async function handleComplete() {
    if (!stocktake) {
      return;
    }
    if (getCurrentQueryData<Stocktake | null>(client, stocktakeKey)?.id !== stocktake.id) {
      throw new Error("The stocktake has changed or is still refreshing. Check the stocktake and try again.");
    }
    setCompleting(true);
    onError("");
    try {
      await completeStocktake(stocktake.id);
      onStocktakeChange(null);
      setActiveLine(null);
      onSuccess(`Stocktake at ${stocktake.location_name} completed.`);
      await onReload();
    } finally {
      setCompleting(false);
    }
  }

  if (!stocktake) {
    return (
      <Stack gap={5}>
        <p className="cds--type-body-01">
          Start a stocktake at your standing location (switch at top), then scan each SKU to count.
        </p>
        <Button
          size="lg"
          disabled={starting || !floorLocationId}
          onClick={() => void handleStart()}
        >
          {starting ? "Starting…" : "Start stocktake"}
        </Button>
        <Link href="/stocktakes">Full stocktakes table</Link>
      </Stack>
    );
  }

  const locationMismatch =
    floorLocationId && stocktake.location_id !== floorLocationId;

  return (
    <Stack gap={5}>
      {confirmation}
      <div>
        <h2 className="cds--type-productive-heading-03">{stocktake.location_name}</h2>
        <p className="cds--type-body-01">In-progress stocktake — scan to count that SKU.</p>
      </div>
      {locationMismatch ? (
        <InlineNotification
          kind="warning"
          title="Different standing location"
          subtitle="Switch to the stocktake location at the top, or complete this count on the desktop Stocktakes page."
          hideCloseButton
          lowContrast
        />
      ) : null}
      <WmsScanField
        id="wms-count-barcode"
        labelText="Scan SKU"
        placeholder="Scan or type our barcode"
        value={barcode}
        onChange={setBarcode}
        onSubmit={(code) => void handleLookup(code)}
      />
      <Button
        size="lg"
        disabled={lookingUp || !barcode.trim()}
        onClick={() => void handleLookup()}
      >
        {lookingUp ? "Looking up…" : "Lookup"}
      </Button>
      {activeLine ? (
        <div className="firstout-wms-line-card">
          <p className="cds--type-body-01">
            <strong>{activeLine.our_ref}</strong> — {activeLine.name}
          </p>
          <p className="cds--type-label-01 firstout-muted-text">
            Expected {formatQuantity(activeLine.expected_qty)}
            {activeLine.counted_qty !== null ? ` • Counted ${formatQuantity(activeLine.counted_qty)}` : ""}
          </p>
          <TextInput
            id="wms-count-qty"
            labelText="Counted qty"
            type="number"
            min={0}
            step={QUANTITY_STEP}
            helperText="Zero or more, with up to 4 decimal places."
            value={countQty}
            onChange={(event) => setCountQty(event.target.value)}
            inputMode="decimal"
            invalid={numericCountQty !== "" && Boolean(countError)}
            invalidText={countError ?? undefined}
          />
          <Button size="lg" disabled={saving || !isQuantity(numericCountQty, "nonnegative")} onClick={() => void handleSaveCount()}>
            {saving ? "Saving…" : "Save count"}
          </Button>
        </div>
      ) : null}
      <Button
        size="lg"
        disabled={completing}
        onClick={(event) => confirm(event.currentTarget, {
          heading: "Complete stocktake?",
          description: `Post the counted differences to inventory at ${stocktake.location_name} and unlock the location.`,
          primaryText: "Complete & Adjust",
          onSubmit: handleComplete,
        })}
      >
        {completing ? "Completing…" : "Complete stocktake"}
      </Button>
      <Link href="/stocktakes">Full stocktakes table</Link>
    </Stack>
  );
}

type TransferTabProps = {
  canMutate: boolean;
  floorLocationId: string;
  locations: Location[];
  onError: (message: string) => void;
  onSuccess: (message: string) => void;
  onTransferred: () => Promise<void>;
};

function fullQtyReceivePayload(transfer: Transfer) {
  return {
    lines: transfer.lines.map((line) => ({
      line_id: line.id,
      qty_received: line.qty_dispatched,
    })),
  };
}

function TransferTab({
  canMutate,
  floorLocationId,
  locations,
  onError,
  onSuccess,
  onTransferred,
}: TransferTabProps) {
  const client = useQueryClient();
  const { confirm, confirmation } = useActionConfirmation();
  const [barcode, setBarcode] = useState("");
  const [fromLocationId, setFromLocationId] = useState(floorLocationId);
  const [toLocationId, setToLocationId] = useState("");
  const [fromBinId, setFromBinId] = useState("");
  const [toBinId, setToBinId] = useState("");
  const [qty, setQty] = useState("1");
  const [submitting, setSubmitting] = useState<"draft" | "dispatch" | null>(null);
  const [lastDraft, setLastDraft] = useState<Transfer | null>(null);
  const [inboundDestId, setInboundDestId] = useState(floorLocationId);
  const inboundKey = ["transfers", "wms", "in-transit", inboundDestId];
  const inboundQuery = useQuery({
    queryKey: inboundKey,
    queryFn: () => listTransfers({ status: "in_transit", to_location_id: inboundDestId }),
    enabled: canMutate && Boolean(inboundDestId),
  });
  const inbound = inboundQuery.data ?? [];
  const [inboundBusyId, setInboundBusyId] = useState<string | null>(null);
  const { activeBins: fromBins, defaultBinId: fromDefaultBinId, current: fromBinsCurrent } =
    useLocationBins(fromLocationId);
  const { activeBins: toBins, defaultBinId: toDefaultBinId, current: toBinsCurrent } = useLocationBins(toLocationId);

  const lookup = useScannedSku(barcode);
  const selectedSku = lookup.sku;
  const resolvedSkuId = selectedSku?.id;
  const levelsKey = [...queryKeys.inventory, "levels", resolvedSkuId];
  const levels = useQuery({
    queryKey: levelsKey,
    queryFn: () => listInventoryLevels(resolvedSkuId!),
    enabled: Boolean(resolvedSkuId),
  });
  const skuInventory = levels.data?.[0];
  const sourceOnHand =
    skuInventory?.locations.find((loc) => loc.location_id === fromLocationId)?.on_hand ?? 0;

  const destinationOptions = locations.filter((loc) => loc.id !== fromLocationId);
  const sourceOptions = locations.filter((loc) => loc.id !== toLocationId);

  const numericQty = qty.trim() === "" ? "" : Number(qty);
  const qtyError = quantityError(numericQty);
  const formValid =
    Boolean(fromLocationId && toLocationId && resolvedSkuId) && lookup.current && currentForWrite(levels) &&
    (!fromBinId || fromBinsCurrent) && (!toBinId || toBinsCurrent) &&
    isQuantity(numericQty) &&
    numericQty <= sourceOnHand;

  useEffect(() => {
    if (floorLocationId) {
      setFromLocationId(floorLocationId);
      setInboundDestId(floorLocationId);
    }
  }, [floorLocationId]);

  if (!canMutate) {
    return (
      <InlineNotification
        kind="warning"
        title="Read only"
        subtitle="WMS create and dispatch need owner or warehouse. Till users receive inbound transfers on the Transfers page."
        hideCloseButton
        lowContrast
      />
    );
  }

  function draftPayload() {
    if (!formValid || !resolvedSkuId || !isQuantity(numericQty)) {
      return null;
    }
    return {
      from_location_id: fromLocationId,
      to_location_id: toLocationId,
      lines: [
        {
          sku_id: resolvedSkuId,
          qty: numericQty,
          from_bin_id: optionalMovementBinId(fromBinId, fromDefaultBinId),
          to_bin_id: optionalMovementBinId(toBinId, toDefaultBinId),
        },
      ],
    };
  }

  function resetLine() {
    setBarcode("");
    setQty("1");
  }

  async function handleSaveDraft() {
    const payload = draftPayload();
    if (!payload) {
      return;
    }
    setSubmitting("draft");
    onError("");
    try {
      const created = await createTransfer(payload);
      setLastDraft(created);
      onSuccess(
        `${created.transfer_number} saved as draft. Destination stock is unchanged until receive.`,
      );
      resetLine();
      await onTransferred();
    } catch (err) {
      if (err instanceof ApiError && (err.status === 409 || err.status === 400)) {
        onError(err.message);
      } else {
        onError(err instanceof Error ? err.message : "Failed to save transfer draft.");
      }
    } finally {
      setSubmitting(null);
    }
  }

  function confirmDispatch(launcher: HTMLElement) {
    let draft = lastDraft;
    const payload = draftPayload();
    if (!draft && !payload) return;

    const source = draft?.from_location_name ?? locations.find((loc) => loc.id === fromLocationId)?.name;
    const destination = draft?.to_location_name ?? locations.find((loc) => loc.id === toLocationId)?.name;
    const heading = draft ? `Dispatch ${draft.transfer_number}?` : "Create and dispatch transfer?";
    confirm(launcher, {
      heading,
      description: `Remove the dispatched quantities from ${source ?? "the source location"}. Stock will be added to ${destination ?? "the destination"} on receipt.`,
      primaryText: "Dispatch transfer",
      onSubmit: async () => {
        setSubmitting("dispatch");
        onError("");
        try {
          if (!draft && payload) {
            if (
              getCurrentQueryData(client, lookup.queryKey) !== selectedSku ||
              getCurrentQueryData(client, levelsKey) !== levels.data
            ) {
              throw new Error("The source stock has changed or is still refreshing. Check the quantity and try again.");
            }
            draft = await createTransfer(payload);
            setLastDraft(draft);
          }
          if (!draft) return;
          const dispatched = await dispatchTransfer(draft.id);
          setLastDraft(null);
          onSuccess(
            `${dispatched.transfer_number} dispatched. Source stock decreased. Destination stock updates only after receive.`,
          );
          resetLine();
          try {
            await onTransferred();
            if (inboundDestId) await inboundQuery.refetch({ throwOnError: true });
          } catch (err) {
            onError(err instanceof Error ? err.message : "Could not refresh transfers.");
          }
        } finally {
          setSubmitting(null);
        }
      },
    });
  }

  async function handleInboundReceive(entry: Transfer) {
    const currentEntry = getCurrentQueryData<Transfer[]>(client, inboundKey)?.find((item) => item.id === entry.id);
    if (currentEntry !== entry) {
      throw new Error("The transfer has changed or is still refreshing. Check the transfer and try again.");
    }
    setInboundBusyId(entry.id);
    onError("");
    try {
      const received = await receiveTransfer(entry.id, fullQtyReceivePayload(entry));
      onSuccess(`${received.transfer_number} received. Destination stock updated.`);
      try {
        await Promise.all([inboundQuery.refetch({ throwOnError: true }), onTransferred()]);
      } catch (err) {
        onError(err instanceof Error ? err.message : "Could not refresh transfers.");
      }
    } finally {
      setInboundBusyId(null);
    }
  }

  async function handleInboundPrint(entry: Transfer) {
    setInboundBusyId(entry.id);
    onError("");
    try {
      await downloadTransferPdf(entry.id, entry.transfer_number);
      onSuccess(`Downloaded ${entry.transfer_number} transfer note.`);
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to download transfer note.");
    } finally {
      setInboundBusyId(null);
    }
  }

  return (
    <Stack gap={5}>
      {confirmation}
      <WmsScanField
        id="wms-transfer-barcode"
        labelText="Scan piece"
        placeholder="Scan or type our barcode"
        helperText="Scan the piece being moved, then set quantity and destination."
        value={barcode}
        onChange={setBarcode}
      />
      {(lookup.error || levels.error) && <InlineNotification kind="error" title="Stock lookup failed" subtitle={(lookup.error ?? levels.error)?.message} hideCloseButton lowContrast />}
      {barcode.trim() && lookup.sku === null ? (
        <InlineNotification
          kind="warning"
          title="Unknown barcode"
          subtitle="No catalogue SKU matches that our barcode."
          hideCloseButton
          lowContrast
        />
      ) : null}
      {selectedSku ? (
        <div className="firstout-wms-line-card">
          <p className="cds--type-body-01">
            <strong>{selectedSku.our_ref}</strong> — {selectedSku.name}
          </p>
        </div>
      ) : null}
      <TextInput
        id="wms-transfer-qty"
        labelText="Quantity"
        type="number"
        min={QUANTITY_STEP}
        step={QUANTITY_STEP}
        helperText="Greater than zero, with up to 4 decimal places."
        value={qty}
        onChange={(event) => setQty(event.target.value)}
        inputMode="decimal"
        invalid={Boolean(resolvedSkuId) && (Boolean(qtyError) || Number(numericQty) > sourceOnHand)}
        invalidText={qtyError ?? `Only ${formatQuantity(sourceOnHand)} available at source`}
        disabled={!resolvedSkuId}
      />
      {lastDraft ? (
        <InlineNotification
          kind="info"
          title={lastDraft.transfer_number}
          subtitle="Draft ready. Dispatch decreases source stock; destination still waits for receive."
          hideCloseButton
          lowContrast
        />
      ) : null}
      <Select
        id="wms-transfer-from"
        labelText="From location"
        value={fromLocationId}
        onChange={(event) => {
          setFromLocationId(event.target.value);
          setFromBinId("");
        }}
      >
        <SelectItem value="" text="Select source location" />
        {sourceOptions.map((entry) => (
          <SelectItem key={entry.id} value={entry.id} text={entry.name} />
        ))}
      </Select>
      {fromLocationId ? (
        <BinSelect
          id="wms-transfer-from-bin"
          labelText="From bin (optional)"
          value={fromBinId}
          bins={fromBins}
          onChange={setFromBinId}
          helperText="Leave as default to use the location default bin."
        />
      ) : null}
      <Select
        id="wms-transfer-to"
        labelText="To location"
        value={toLocationId}
        onChange={(event) => {
          setToLocationId(event.target.value);
          setToBinId("");
        }}
      >
        <SelectItem value="" text="Select destination location" />
        {destinationOptions.map((entry) => (
          <SelectItem key={entry.id} value={entry.id} text={entry.name} />
        ))}
      </Select>
      {toLocationId ? (
        <BinSelect
          id="wms-transfer-to-bin"
          labelText="To bin (optional)"
          value={toBinId}
          bins={toBins}
          onChange={setToBinId}
          helperText="Leave as default to use the location default bin."
        />
      ) : null}
      {fromLocationId && resolvedSkuId ? (
        <p className="cds--type-body-01">
          On hand at source: <strong>{formatQuantity(sourceOnHand)}</strong>
        </p>
      ) : null}
      <p className="cds--type-label-01 firstout-muted-text">
        Save draft does not move stock. Dispatch decreases source only — destination stock updates on
        receive.
      </p>
      <Button
        size="lg"
        disabled={submitting !== null || !formValid}
        onClick={() => void handleSaveDraft()}
      >
        {submitting === "draft" ? "Saving…" : "Save draft"}
      </Button>
      <Button
        kind="secondary"
        size="lg"
        disabled={submitting !== null || (!lastDraft && !formValid)}
        onClick={(event) => confirmDispatch(event.currentTarget)}
      >
        {submitting === "dispatch" ? "Dispatching…" : "Dispatch"}
      </Button>
      <h2 className="cds--type-productive-heading-03">Inbound receive</h2>
      <p className="cds--type-body-01">
        Receive in-transit transfers into a destination. This is the step that increases dest
        on-hand.
      </p>
      <Select
        id="wms-inbound-dest"
        labelText="Destination location"
        value={inboundDestId}
        onChange={(event) => setInboundDestId(event.target.value)}
      >
        <SelectItem value="" text="Select destination" />
        {locations.map((entry) => (
          <SelectItem key={entry.id} value={entry.id} text={entry.name} />
        ))}
      </Select>
      {inboundQuery.error && <>
        <InlineNotification kind="error" title="Could not load inbound transfers" subtitle={inboundQuery.error.message} hideCloseButton lowContrast />
        <Button kind="ghost" size="sm" onClick={() => void inboundQuery.refetch()}>Retry</Button>
      </>}
      {inboundDestId && inbound.length === 0 ? (
        <p className="cds--type-body-01">No inbound transfers in transit to this location.</p>
      ) : null}
      {inbound.map((entry) => {
        const busy = inboundBusyId === entry.id;
        const summary = entry.lines
          .map((line) => `${formatQuantity(line.qty_dispatched)} × ${line.sku_our_ref}`)
          .join(", ");
        return (
          <div key={entry.id} className="firstout-wms-line-card">
            <p className="cds--type-body-01">
              <strong>{entry.transfer_number}</strong> — {entry.from_location_name} →{" "}
              {entry.to_location_name}
            </p>
            <p className="cds--type-label-01 firstout-muted-text">{summary || "No lines"}</p>
            <Button
              size="sm"
              disabled={busy || !currentForWrite(inboundQuery)}
              onClick={(event) => confirm(event.currentTarget, {
                heading: `Receive ${entry.transfer_number}?`,
                description: `Receive all dispatched quantities into ${entry.to_location_name} and close the transfer.`,
                primaryText: "Receive transfer",
                onSubmit: () => handleInboundReceive(entry),
              })}
            >
              {busy ? "Receiving…" : "Receive"}
            </Button>{" "}
            <Button
              kind="ghost"
              size="sm"
              disabled={busy}
              onClick={() => void handleInboundPrint(entry)}
            >
              Print PDF
            </Button>
          </div>
        );
      })}
      <Link href="/transfers">Full transfers page</Link>
    </Stack>
  );
}

type FulfillmentTabProps = {
  reload: () => Promise<unknown>;
  canMutate: boolean;
  onError: (message: string) => void;
  onSuccess: (message: string) => void;
};

function PickTab({
  canMutate,
  onError,
  onSuccess,
  picks,
  reload,
}: FulfillmentTabProps & { picks: PickDocument[] }) {
  const [barcode, setBarcode] = useState("");
  const [submitting, setSubmitting] = useState(false);

  async function advancePick(code: string) {
    if (!canMutate) {
      onError("You cannot mutate picks.");
      return;
    }
    setSubmitting(true);
    try {
      const sku = await getSkuByBarcode(code.trim());
      if (!sku) {
        onError("Unknown barcode.");
        return;
      }
      const pick = picks.find((entry) =>
        entry.sku_id === sku.id || entry.lines.some((line) => line.sku_id === sku.id),
      );
      if (!pick) {
        onError("No open sales-order pick for that SKU.");
        return;
      }
      if (pick.status === "draft") {
        const confirmed = await confirmPick(pick.id, pick.needs_confirm);
        onSuccess(`Confirmed ${confirmed.pick_number}. Scan again to stage.`);
      } else if (pick.status === "confirmed") {
        const staged = await completePick(pick.id);
        onSuccess(`${staged.pick_number} is ${staged.status}.`);
      } else {
        onSuccess(`${pick.pick_number} is ${pick.status}.`);
      }
      setBarcode("");
      await reload();
    } catch (err) {
      onError(err instanceof ApiError ? err.message : "Could not update pick.");
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Stack gap={5}>
      <WmsScanField
        id="wms-pick-scan"
        labelText="Scan SKU"
        value={barcode}
        onChange={setBarcode}
        onSubmit={(code) => void advancePick(code)}
        disabled={!canMutate || submitting}
      />
      {picks.length === 0 ? (
        <p className="cds--type-body-01">No open sales-order picks.</p>
      ) : (
        picks.map((pick) => (
          <div key={pick.id} className="firstout-wms-line-card">
            <strong>{pick.pick_number}</strong>
            <p className="cds--type-body-01">
              {pick.sku_our_ref || pick.lines[0]?.sku_our_ref || "Item"} · {pick.status}
            </p>
          </div>
        ))
      )}
      <Link href="/picks">Full picks page</Link>
    </Stack>
  );
}

function PackTab({
  canMutate,
  onError,
  onSuccess,
  deliveries,
  reload,
}: FulfillmentTabProps & { deliveries: DeliveryListItem[] }) {
  const [barcode, setBarcode] = useState("");
  const [cartonCount, setCartonCount] = useState("");
  const [submitting, setSubmitting] = useState(false);

  async function packFromScan(input: string) {
    const code = input.trim();
    if (!code) return;
    if (!canMutate) {
      onError("You cannot pack deliveries.");
      return;
    }
    setSubmitting(true);
    try {
      const sku = await getSkuByBarcode(code);
      const matches = await listDeliveries({
        status: "draft", limit: 50,
        ...(sku ? { line_sku_id: sku.id } : { line_description: code }),
      });
      const ids = new Set(matches.items.map((item) => item.id));
      const match = deliveries.find((item) => ids.has(item.id));
      if (!match) {
        onError("No draft delivery line for that scan.");
        return;
      }
      const cartons = parsePositiveInt(cartonCount);
      await packDelivery(match.id, cartons ?? undefined);
      onSuccess(`Packed ${match.delivery_number}.`);
      setBarcode("");
      await reload();
    } catch (err) {
      onError(err instanceof ApiError ? err.message : "Could not pack delivery.");
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <Stack gap={5}>
      <WmsScanField
        id="wms-pack-scan"
        labelText="Scan into delivery"
        value={barcode}
        onChange={setBarcode}
        onSubmit={(code) => void packFromScan(code)}
        disabled={!canMutate || submitting}
      />
      <TextInput
        id="wms-carton-count"
        labelText="Carton count (optional)"
        value={cartonCount}
        onChange={(event) => setCartonCount(event.target.value)}
      />
      {deliveries.length === 0 ? (
        <p className="cds--type-body-01">No draft deliveries to pack.</p>
      ) : (
        deliveries.map((entry) => (
          <div key={entry.id} className="firstout-wms-line-card">
            <strong>{entry.delivery_number}</strong>
            <p className="cds--type-body-01">
              {entry.customer_name} · {entry.line_count} lines
            </p>
          </div>
        ))
      )}
      <Link href="/deliveries">Full deliveries page</Link>
    </Stack>
  );
}

function DeliverTab({ canMutate, onError, onSuccess, deliveries, reload }: FulfillmentTabProps & { deliveries: DeliveryListItem[] }) {
  const [tracking, setTracking] = useState("");
  const [carrier, setCarrier] = useState("");
  const [submitting, setSubmitting] = useState<string | null>(null);

  async function handleLoad(id: string) {
    if (!canMutate) {
      onError("You cannot load deliveries.");
      return;
    }
    setSubmitting(id);
    try {
      const row = await loadDelivery(id);
      onSuccess(`Loaded ${row.delivery_number}.`);
      await reload();
    } catch (err) {
      onError(err instanceof ApiError ? err.message : "Could not load delivery.");
    } finally {
      setSubmitting(null);
    }
  }

  async function handleComplete(id: string) {
    if (!canMutate) {
      onError("You cannot complete deliveries.");
      return;
    }
    setSubmitting(id);
    try {
      if (tracking.trim() || carrier.trim()) {
        await updateDeliveryTracking(id, {
          tracking_number: tracking.trim() || undefined,
          carrier: carrier.trim() || undefined,
        });
      }
      const row = await completeDelivery(id, {
        tracking_number: tracking.trim() || undefined,
        carrier: carrier.trim() || undefined,
      });
      onSuccess(`Delivered ${row.delivery_number}.`);
      setTracking("");
      setCarrier("");
      await reload();
    } catch (err) {
      onError(err instanceof ApiError ? err.message : "Could not complete delivery.");
    } finally {
      setSubmitting(null);
    }
  }

  return (
    <Stack gap={5}>
      <TextInput
        id="wms-tracking"
        labelText="Tracking number"
        value={tracking}
        onChange={(event) => setTracking(event.target.value)}
      />
      <TextInput
        id="wms-carrier"
        labelText="Carrier"
        value={carrier}
        onChange={(event) => setCarrier(event.target.value)}
      />
      {deliveries.length === 0 ? (
        <p className="cds--type-body-01">No packed or loaded deliveries.</p>
      ) : (
        deliveries.map((entry) => (
          <div key={entry.id} className="firstout-wms-line-card">
            <strong>{entry.delivery_number}</strong>
            <p className="cds--type-body-01">
              {entry.customer_name} · {entry.status}
            </p>
            {entry.status === "packed" ? (
              <Button
                size="sm"
                disabled={!canMutate || submitting !== null}
                onClick={() => void handleLoad(entry.id)}
              >
                {submitting === entry.id ? "Loading…" : "Load"}
              </Button>
            ) : (
              <Button
                size="sm"
                disabled={!canMutate || submitting !== null}
                onClick={() => void handleComplete(entry.id)}
              >
                {submitting === entry.id ? "Saving…" : "Mark delivered"}
              </Button>
            )}
          </div>
        ))
      )}
      <Link href="/deliveries">Full deliveries page</Link>
    </Stack>
  );
}
