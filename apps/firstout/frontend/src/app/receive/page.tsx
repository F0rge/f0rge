"use client";

import { Button, InlineNotification, Select, SelectItem, Stack } from "@carbon/react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect, useState } from "react";

import { LocationBinFields } from "@/components/bin-select";
import { ErrorNotice } from "@/components/error-notice";
import { InboundOrderLines, InboundOrderSummary, inboundOrdersAdapter } from "@/components/inbound-orders";
import { RecordWorkspace } from "@/components/record-workspace";
import { WorkspaceLoader } from "@/components/workspace-loader";
import { useAction } from "@/hooks/use-action";
import { useLocationBins } from "@/hooks/use-location-bins";
import { canReceive, isActiveLocation, receivePurchaseOrder, type WorkspaceInboundOrderRow } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { optionalMovementBinId } from "@/lib/bin-helpers";
import { referenceQueries } from "@/lib/queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import { receiveLandingSearch, receiveState, recordSearch } from "@/lib/warehouse";

/** Receive one landed purchase order into an active location and bin. */
function ReceiveForm({ order, onReceived, onError }: {
  order: WorkspaceInboundOrderRow;
  /** Resolves once the list shows the order as received, so Receive stays disabled until then. */
  onReceived: (message: string) => Promise<void>;
  onError: (message: string | null) => void;
}) {
  const locationsQuery = useQuery(referenceQueries.locations);
  const settingsQuery = useQuery(referenceQueries.settings);
  const locations = (locationsQuery.data ?? []).filter(isActiveLocation);
  const defaultReceiveLocationId = settingsQuery.data?.default_receive_location_id ?? null;
  // null until the user picks; then their choice wins while it is still an active location.
  const [chosenLocationId, setLocationId] = useState<string | null>(null);
  const [binId, setBinId] = useState("");
  const [submitting, run] = useAction(onError);
  const locationId =
    chosenLocationId !== null && (chosenLocationId === "" || locations.some((entry) => entry.id === chosenLocationId))
      ? chosenLocationId
      : defaultReceiveLocationId && locations.some((entry) => entry.id === defaultReceiveLocationId)
        ? defaultReceiveLocationId
        : "";
  const { activeBins, defaultBinId, current: binsCurrent } = useLocationBins(locationId);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a new location starts on its default bin
    setBinId(defaultBinId);
  }, [locationId, defaultBinId]);

  async function receive() {
    if (!locationId || (binId && !binsCurrent)) return;
    await run(async () => {
      await receivePurchaseOrder({
        purchase_order_id: order.id,
        location_id: locationId,
        bin_id: optionalMovementBinId(binId, defaultBinId),
      });
      const location = locations.find((entry) => entry.id === locationId);
      await onReceived(`Received ${order.po_number} into ${location?.name ?? "location"}. Inventory updated.`);
      // A 409 (stocktake lock, not landed, already received) carries its reason.
    }, "Failed to receive purchase order.");
  }

  return (
    <Stack gap={5}>
      {locationsQuery.error || settingsQuery.error ? (
        <InlineNotification
          kind="error"
          title="Could not load locations"
          subtitle={(locationsQuery.error ?? settingsQuery.error)?.message}
          hideCloseButton
          lowContrast
        />
      ) : null}
      <Select id="receive-location" labelText="Location" value={locationId} onChange={(event) => setLocationId(event.target.value)}>
        <SelectItem value="" text="Select a location" />
        {locations.map((entry) => (
          <SelectItem key={entry.id} value={entry.id} text={entry.name} />
        ))}
      </Select>
      <LocationBinFields idPrefix="receive" locationId={locationId} bins={activeBins} value={binId} onChange={setBinId} includeScan />
      <div>
        <Button disabled={submitting || !locationId || Boolean(binId && !binsCurrent)} onClick={() => void receive()}>
          {submitting ? "Receiving…" : "Receive"}
        </Button>
      </div>
    </Stack>
  );
}

function ReceiveContent() {
  const router = useRouter();
  const pathname = usePathname();
  const params = useSearchParams();
  const { user } = useAuth();
  const canRecv = canReceive(user);
  const client = useQueryClient();
  const locations = useQuery(referenceQueries.locations).data ?? [];
  const [success, setSuccess] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Open on landed orders, the ones ready to receive; ?po=<id> selects that order.
  const landing = receiveLandingSearch(new URLSearchParams(params.toString()));
  useEffect(() => {
    if (landing !== null) router.replace(`${pathname}?${landing}`, { scroll: false });
  }, [landing, pathname, router]);

  async function received(id: string, message: string) {
    // Show the order where it now is: selected in the Received view, not the next landed order.
    router.replace(`${pathname}?${recordSearch(new URLSearchParams(params.toString()), id, adapter.defaultSort, true)}`, { scroll: false });
    await Promise.all([
      client.invalidateQueries({ queryKey: ["record-workspace"] }),
      client.invalidateQueries({ queryKey: ["purchase-orders"] }),
      client.invalidateQueries({ queryKey: ["inventory"] }),
    ]);
    setSuccess(message);
  }

  const adapter = inboundOrdersAdapter({
    title: "Receive",
    description: "Receive a landed purchase order into an active location.",
    viewingReceived: params.get("lifecycle") === "archived",
  });

  return (
    <Stack gap={6}>
      {!canRecv ? (
        <InlineNotification
          kind="warning"
          title="Permission required"
          subtitle="Only owner and warehouse roles can receive stock."
          hideCloseButton
          lowContrast
        />
      ) : null}
      {success ? (
        <InlineNotification kind="success" title="Received" subtitle={success} onCloseButtonClick={() => setSuccess(null)} lowContrast />
      ) : null}
      <ErrorNotice error={error} onClose={() => setError(null)} />
      {/* Wait for the landing redirect, so the unfiltered list is never fetched first. */}
      {landing === null ? <RecordWorkspace<WorkspaceInboundOrderRow>
        adapter={adapter}
        headerActions={<Button kind="tertiary" href="/stock">Stock on hand</Button>}
        renderDetails={(item) => {
          const state = receiveState(item);
          const receivedInto = locations.find((loc) => loc.id === item.received_location_id)?.name;
          return (
            <Stack gap={5}>
              <InboundOrderSummary order={item} receivedInto={receivedInto} />
              <InboundOrderLines id={item.id} />
              {state === "not_landed" ? (
                <InlineNotification kind="info" title="Not landed yet" subtitle="Receive after landing." hideCloseButton lowContrast />
              ) : null}
              {state === "ready" && canRecv ? (
                <ReceiveForm
                  key={item.id}
                  order={item}
                  onError={setError}
                  onReceived={(message) => received(item.id, message)}
                />
              ) : null}
              <div>
                <Button kind="ghost" size="sm" href={`/purchase-orders/${item.id}`}>View PO detail</Button>
              </div>
            </Stack>
          );
        }}
      /> : <WorkspaceLoader />}
    </Stack>
  );
}

export default function ReceivePage() {
  const { user } = useAuth();
  return (
    <Suspense>
      <ReceiveContent key={workspaceIdentity(user)} />
    </Suspense>
  );
}
