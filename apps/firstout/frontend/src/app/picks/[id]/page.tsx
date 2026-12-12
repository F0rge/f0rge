"use client";

import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { PageLoading } from "@/components/page-loading";
import {
  Button,
  Checkbox,
  InlineNotification,
  Select,
  SelectItem,
  Stack,
  Tag,
} from "@carbon/react";
import { useParams, useRouter } from "next/navigation";
import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { queryKeys, referenceQueries } from "@/lib/queries";
import { pickDefaultsQuery, pickDetailQuery } from "@/lib/pick-queries";
import { workspaceIdentity } from "@/lib/record-workspace";
import { currentForWrite, getCurrentQueryData, isAccessDenied } from "@/lib/query-client";
import { SkuLink } from "@/components/sku-link";

import { PickMatrix } from "@/components/pick-matrix";
import {
  ApiError,
  canMutatePicks,
  cancelPick,
  completePick,
  confirmPick,
  downloadPickPdf,
  isActiveLocation,
  updatePick,
  type PickDocument,
} from "@/lib/api";
import { useAuth } from "@/lib/auth";
import {
  PICK_STATUS_LABELS,
  allocationsPayload,
  canCancelPick,
  canCompletePick,
  canConfirmPick,
  firstWarehouseId,
  isConfirmSplitRequiredMessage,
  isPickEditable,
  onHandFromLines,
  pickStatusTagType,
  qtyMapFromAllocations,
  type PickQtyMap,
} from "@/lib/picks";

export default function PickDetailPage() {
  const params = useParams<{ id: string }>();
  return <PickDetail key={params.id} id={params.id} />;
}

function PickDetail({ id }: { id: string }) {
  const router = useRouter();
  const { user } = useAuth();
  const client = useQueryClient();
  const canMutate = canMutatePicks(user);
  const detailOptions = pickDetailQuery(id);
  const detail = useQuery({ ...detailOptions, enabled: !!user });
  const locations = useQuery({ ...referenceQueries.locations, enabled: !!user });
  const pick = detail.data;
  const lines = pick?.lines ?? [];
  const hasSavedAllocations = lines.some((line) => line.allocations.some((entry) => entry.qty > 0));
  const wantsDefaults = !!pick?.kit_sku_id && canMutate && isPickEditable(pick.status) &&
    lines.length > 0 && !hasSavedAllocations;
  const defaults = useQuery({ ...pickDefaultsQuery(id), enabled: wantsDefaults });
  const reads = wantsDefaults ? [detail, locations, defaults] : [detail, locations];
  const failed = reads.filter((query) => query.isError);
  const denied = failed.some((query) => isAccessDenied(query.error));
  const readError = failed[0]?.error;

  const [edits, setEdits] = useState<PickQtyMap>({});
  const [stagingEdit, setStagingEdit] = useState<string>();
  const [collectEdit, setCollectEdit] = useState<boolean>();
  const [ackSplit, setAckSplit] = useState(false);
  const [confirmSplitRequired, setConfirmSplitRequired] = useState(false);
  const { confirm, confirmation } = useActionConfirmation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const activeLocations = (locations.data ?? []).filter(isActiveLocation);
  const retryingStaging = pick?.status === "picking";
  const originalStagingId = retryingStaging ? pick.staging_location_id : null;
  const stagingLocationId = originalStagingId ?? stagingEdit ?? (pick?.staging_location_id || firstWarehouseId(activeLocations));
  const collectFromShowroom = (retryingStaging ? undefined : collectEdit) ?? pick?.collect_from_showroom ?? false;
  const qty = qtyMapFromAllocations(wantsDefaults && defaults.data ? defaults.data.lines : lines);
  for (const [skuId, amounts] of Object.entries(edits)) {
    qty[skuId] = { ...qty[skuId], ...amounts };
  }
  const onHand = onHandFromLines(lines);
  const needsConfirm = pick?.needs_confirm;
  const qtyShort = pick?.qty_short;

  const current = !!user && !denied && currentForWrite(detail);
  const allocationCurrent = current && currentForWrite(locations) && (!wantsDefaults || currentForWrite(defaults));
  const readOnly = !canMutate || !pick || !isPickEditable(pick.status) || busy;

  function handleQtyChange(skuId: string, locationId: string, amount: number) {
    setEdits((previous) => ({
      ...previous,
      [skuId]: { ...previous[skuId], [locationId]: amount },
    }));
  }

  function applyPick(updated: PickDocument) {
    client.setQueryData(detailOptions.queryKey, updated);
    setEdits({});
    setAckSplit(false);
    setConfirmSplitRequired(false);
    setCollectEdit(undefined);
    setStagingEdit(undefined);
    void client.invalidateQueries({ queryKey: queryKeys.picks });
    void client.invalidateQueries({ queryKey: ["record-workspace", workspaceIdentity(user), "picks"] });
  }

  async function handleSave() {
    if (!pick || readOnly || !allocationCurrent) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await updatePick(pick.id, allocationsPayload(lines, qty));
      applyPick(updated);
      setNotice("Allocations saved.");
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Failed to save allocations.");
    } finally {
      setBusy(false);
    }
  }

  async function handleConfirm() {
    if (!pick || !canMutate || !allocationCurrent || !canConfirmPick(pick.status)) {
      return;
    }
    const requireAck = needsConfirm || confirmSplitRequired;
    if (requireAck && !ackSplit) {
      setError("Acknowledge the split before confirming.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await confirmPick(pick.id, requireAck && ackSplit ? true : undefined);
      applyPick(updated);
      setNotice(`${updated.pick_number || "Pick"} confirmed.`);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && isConfirmSplitRequiredMessage(err.message)) {
        setConfirmSplitRequired(true);
        setError(err.message);
      } else {
        setError(err instanceof ApiError ? err.message : "Failed to confirm pick.");
      }
    } finally {
      setBusy(false);
    }
  }

  async function handleComplete() {
    if (!pick || !canMutate || !current || !currentForWrite(locations) || !canCompletePick(pick.status)) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await completePick(pick.id, {
        ...(stagingLocationId ? { staging_location_id: stagingLocationId } : {}),
        collect_from_showroom: collectFromShowroom,
      });
      applyPick(updated);
      const number = updated.pick_number || "Pick";
      setNotice(updated.status === "staged" ? `${number} staged.` : `${number} is awaiting transfer receipt.`);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Failed to complete pick.");
    } finally {
      setBusy(false);
    }
  }

  async function handleCancel() {
    if (!pick || !canMutate || !current || !canCancelPick(pick.status)) {
      return;
    }
    if (getCurrentQueryData<PickDocument>(client, detailOptions.queryKey) !== pick) {
      throw new Error("The pick has changed or is still refreshing. Check the pick and try again.");
    }
    setBusy(true);
    setError(null);
    try {
      const updated = await cancelPick(pick.id);
      applyPick(updated);
      setNotice(`${updated.pick_number || "Pick"} cancelled.`);
    } finally {
      setBusy(false);
    }
  }

  async function handlePrint() {
    if (!pick) {
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await downloadPickPdf(pick.id, pick.pick_number || "pick");
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Failed to print pick slip.");
    } finally {
      setBusy(false);
    }
  }

  const showSplitBanner = pick?.status === "draft" && (needsConfirm || confirmSplitRequired);
  const fixedStagingLocation = Boolean(originalStagingId);

  const readFailure = readError ? (
    <Stack gap={3}>
      <InlineNotification kind="error" title="Could not load pick data" subtitle={readError.message} hideCloseButton lowContrast />
      <Button kind="secondary" onClick={() => failed.forEach((query) => { void query.refetch(); })}>
        Try again
      </Button>
    </Stack>
  ) : null;
  if (!user || denied) return readFailure;

  return (
    <Stack gap={6}>
      {confirmation}
      <div className="firstout-page-header">
        <div>
          <Button kind="ghost" size="sm" onClick={() => router.push("/picks")}>
            Back to picks
          </Button>
          <h1 className="cds--type-productive-heading-04">
            {pick?.pick_number || "Pick"}
          </h1>
          {pick ? (
            <p className="cds--type-body-01">
              <SkuLink id={pick.sku_id}>{pick.sku_our_ref || pick.sku_id}</SkuLink>
              {pick.sku_name ? ` — ${pick.sku_name}` : ""} × {pick.qty}
            </p>
          ) : null}
        </div>
        {pick ? (
          <Tag type={pickStatusTagType(pick.status)} size="md">
            {PICK_STATUS_LABELS[pick.status]}
          </Tag>
        ) : null}
      </div>

      {readFailure}
      {error ? (
        <InlineNotification
          kind="error"
          title="Error"
          subtitle={error}
          onCloseButtonClick={() => setError(null)}
          lowContrast
        />
      ) : null}
      {notice ? (
        <InlineNotification
          kind="info"
          title="Picks"
          subtitle={notice}
          onCloseButtonClick={() => setNotice(null)}
          lowContrast
        />
      ) : null}
      {showSplitBanner ? (
        <InlineNotification
          kind="warning"
          title="Split pick"
          subtitle="This kit is split across locations. Confirm only after you acknowledge the split."
          hideCloseButton
          lowContrast
        />
      ) : null}
      {qtyShort ? (
        <InlineNotification
          kind="error"
          title="Short pick"
          subtitle="Allocated quantity is short of what the kit needs."
          hideCloseButton
          lowContrast
        />
      ) : null}

      {detail.isPending ? (
        <PageLoading
          label="Loading pick allocations…"
          columns={["Component", "Needed", ...activeLocations.map((location) => location.name), "Picked"]}
          size="sm"
        />
      ) : !pick ? (
        null
      ) : (
        <Stack gap={6}>
          <PickMatrix
            locations={activeLocations}
            lines={lines}
            onHand={onHand}
            qty={qty}
            onQtyChange={handleQtyChange}
            readOnly={readOnly}
          />

          {canMutate && isPickEditable(pick.status) ? (
            <Button kind="secondary" disabled={busy || !allocationCurrent} onClick={() => void handleSave()}>
              Save allocations
            </Button>
          ) : null}

          {canMutate && canConfirmPick(pick.status) ? (
            <Stack gap={4}>
              {showSplitBanner ? (
                <Checkbox
                  id="pick-ack-split"
                  labelText="I acknowledge this split pick"
                  checked={ackSplit}
                  onChange={() => setAckSplit((current) => !current)}
                />
              ) : null}
              <Button
                kind="primary"
                disabled={busy || !allocationCurrent || (showSplitBanner && !ackSplit)}
                onClick={() => void handleConfirm()}
              >
                Confirm pick
              </Button>
            </Stack>
          ) : null}

          <Stack gap={5}>
            <div className="firstout-catalogue-actions">
              <Button kind="tertiary" disabled={busy} onClick={() => void handlePrint()}>
                Print slip
              </Button>
              {canMutate && canCancelPick(pick.status) ? (
                <Button kind="danger--tertiary" disabled={busy || !current} onClick={(event) => confirm(event.currentTarget, {
                  heading: "Cancel pick?",
                  description: `${pick.pick_number || "This pick"} will close and can no longer be completed.`,
                  primaryText: "Cancel pick",
                  danger: true,
                  secondaryText: "Keep pick",
                  onSubmit: handleCancel,
                })}>
                  Cancel
                </Button>
              ) : null}
            </div>
            {canMutate && canCompletePick(pick.status) ? (
              <Stack gap={4}>
                <Select
                  id="pick-staging"
                  labelText="Staging location"
                  helperText={
                    fixedStagingLocation
                      ? "Retry sends missing stock to the original staging location."
                      : "Defaults to the first warehouse location."
                  }
                  disabled={fixedStagingLocation}
                  value={stagingLocationId}
                  onChange={(event) => setStagingEdit(event.target.value)}
                >
                  <SelectItem value="" text="Select location" />
                  {activeLocations.map((location) => (
                    <SelectItem key={location.id} value={location.id} text={location.name} />
                  ))}
                </Select>
                {!retryingStaging ? (
                  <Checkbox
                    id="pick-collect-showroom"
                    labelText="Collect from showroom"
                    checked={collectFromShowroom}
                    onChange={() => setCollectEdit(!collectFromShowroom)}
                  />
                ) : null}
                <Button kind="primary" disabled={busy || !current || !currentForWrite(locations)} onClick={() => void handleComplete()}>
                  {retryingStaging ? "Retry staging" : "Complete"}
                </Button>
              </Stack>
            ) : null}
          </Stack>
        </Stack>
      )}
    </Stack>
  );
}
