"use client";

import { formatDateTime } from "@/lib/dates";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { Button, InlineNotification, Stack, TextInput } from "@carbon/react";
import { Checkmark } from "@carbon/icons-react";
import Link from "next/link";
import { usePathname, useRouter } from "next/navigation";
import { useMemo, useRef, useState } from "react";

import {
  ApiError,
  cancelStocktake,
  completeStocktake,
  lookupStocktakeBarcode,
  patchStocktakeLine,
  type Stocktake,
  type StocktakeLine,
} from "@/lib/api";
import { quantityError } from "@/lib/quantity";
import { mergeWorkspaceSearch, readWorkspaceQuery } from "@/lib/record-workspace";

import { STOCKTAKE_LINES_PREFIX, StocktakeLinesTable, type DraftQty } from "./stocktake-lines-table";

type StocktakeSessionProps = {
  stocktake: Stocktake;
  canMutate: boolean;
  onLinePatched: (line: StocktakeLine) => void;
  onFinished: () => Promise<void>;
  onPause: () => void;
  onError: (message: string) => void;
};

function draftsFromLines(lines: StocktakeLine[]): Record<string, DraftQty> {
  const next: Record<string, DraftQty> = {};
  for (const line of lines) {
    next[line.id] = line.counted_qty ?? "";
  }
  return next;
}

function validateDraft(line: StocktakeLine, draft: DraftQty) {
  const error = draft === "" ? null : quantityError(draft, "nonnegative");
  if (error) {
    throw new Error(`${line.our_ref}: ${error}`);
  }
}

export function StocktakeSession({
  stocktake,
  canMutate,
  onLinePatched,
  onFinished,
  onPause,
  onError,
}: StocktakeSessionProps) {
  const { confirm, confirmation } = useActionConfirmation();
  const [barcode, setBarcode] = useState("");
  const [drafts, setDrafts] = useState<Record<string, DraftQty>>(() =>
    draftsFromLines(stocktake.lines),
  );
  const draftsRef = useRef(drafts);
  const savedDrafts = useRef<Partial<Record<string, DraftQty>>>({ ...drafts });
  const pendingSaves = useRef(new Map<string, Promise<void>>());
  const router = useRouter();
  const pathname = usePathname();
  const [lookingUp, setLookingUp] = useState(false);
  const [busy, setBusy] = useState(false);

  function setDraftValue(lineId: string, value: DraftQty) {
    const next = { ...draftsRef.current, [lineId]: value };
    draftsRef.current = next;
    setDrafts(next);
  }

  function focusCounted(lineId: string, tries = 30): void {
    const input = document.getElementById(`stocktake-counted-${lineId}`);
    if (input instanceof HTMLInputElement) {
      input.focus();
      input.select();
      input.closest("tr")?.scrollIntoView({ block: "center" });
    } else if (tries > 0) {
      // ponytail: waits up to ~30 frames for the table to show the line after a URL write.
      requestAnimationFrame(() => focusCounted(lineId, tries - 1));
    }
  }

  /** The scanned line is on another page or filtered out: search the list for its ref. */
  function showLine(line: StocktakeLine) {
    if (document.getElementById(`stocktake-counted-${line.id}`)) return;
    const params = new URLSearchParams(window.location.search);
    const query = readWorkspaceQuery(params, "our_ref", STOCKTAKE_LINES_PREFIX);
    const search = mergeWorkspaceSearch(params, { ...query, q: line.our_ref, filters: [], offset: 0 }, STOCKTAKE_LINES_PREFIX);
    router.replace(`${pathname}?${search}`, { scroll: false });
  }

  function saveDraft(line: StocktakeLine, draft: DraftQty): Promise<void> {
    async function save() {
      if (draft === savedDrafts.current[line.id]) {
        return;
      }
      let updated: StocktakeLine;
      try {
        updated = await patchStocktakeLine(stocktake.id, line.id, {
          counted_qty: draft === "" ? null : draft,
        });
      } catch (err) {
        // The request may have reached the server even when the response was lost.
        delete savedDrafts.current[line.id];
        throw err;
      }
      savedDrafts.current[line.id] = updated.counted_qty ?? "";
      onLinePatched(updated);
    }

    // A blur may already be saving this line when it is cleared or completed.
    const previous = pendingSaves.current.get(line.id);
    const pending = (previous ? previous.then(save, save) : save()).finally(() => {
      if (pendingSaves.current.get(line.id) === pending) {
        pendingSaves.current.delete(line.id);
      }
    });
    pendingSaves.current.set(line.id, pending);
    return pending;
  }

  async function saveLine(lineId: string) {
    const line = stocktake.lines.find((entry) => entry.id === lineId);
    if (!line || !canMutate || busy) {
      return;
    }
    try {
      const draft = draftsRef.current[lineId];
      validateDraft(line, draft);
      await saveDraft(line, draft);
    } catch (err) {
      onError(err instanceof Error ? err.message : "Failed to save counted quantity.");
    }
  }

  async function flushDrafts() {
    const draftsToSave = stocktake.lines.map((line) => ({
      line,
      draft: draftsRef.current[line.id],
    }));
    for (const { line, draft } of draftsToSave) {
      validateDraft(line, draft);
    }
    const saves = await Promise.allSettled(
      draftsToSave.map(({ line, draft }) => saveDraft(line, draft)),
    );
    const failed = saves.find((save) => save.status === "rejected");
    if (failed) {
      throw failed.reason;
    }
  }

  const categories = useMemo(
    () =>
      [...new Set(stocktake.lines.flatMap((line) => line.category?.trim() || []))]
        .sort()
        .map((category) => ({ value: category, label: category })),
    [stocktake.lines],
  );
  const skuIds = useMemo(() => stocktake.lines.map((line) => line.sku_id), [stocktake.lines]);
  const countedCount = stocktake.lines.filter((line) => drafts[line.id] !== "").length;

  async function handleLookup() {
    const trimmed = barcode.trim();
    if (!canMutate || !trimmed) {
      return;
    }
    setLookingUp(true);
    try {
      const line = await lookupStocktakeBarcode(stocktake.id, { barcode: trimmed });
      setBarcode("");
      showLine(line);
      focusCounted(line.id);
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

  async function handleFinish(action: "complete" | "pause") {
    if (!canMutate) {
      return;
    }
    setBusy(true);
    try {
      await flushDrafts();
      if (action === "pause") {
        onPause();
      } else {
        await completeStocktake(stocktake.id);
        await onFinished();
      }
    } catch (err) {
      if (action === "complete") throw err;
      onError(err instanceof Error ? err.message : `Failed to ${action} stocktake.`);
    } finally {
      setBusy(false);
    }
  }

  async function handleCancel() {
    if (!canMutate) {
      return;
    }
    setBusy(true);
    try {
      await cancelStocktake(stocktake.id);
      await onFinished();
    } finally {
      setBusy(false);
    }
  }

  return (
    <Stack gap={6}>
      {confirmation}
      <p className="cds--type-body-01">
        <Link href="/catalogue">Catalogue</Link>
        {" / "}
        <span className="cds--type-helper-text-01">Stocktakes</span>
      </p>
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">{stocktake.location_name} stocktake</h1>
          <p className="cds--type-body-01">
            Started {formatDateTime(stocktake.started_at)} • {stocktake.category ?? "All categories"} • In progress
          </p>
        </div>
        {canMutate ? (
          <div style={{ display: "flex", gap: "0.75rem", flexWrap: "wrap" }}>
            <Button kind="danger" disabled={busy} onClick={(event) => confirm(event.currentTarget, {
              heading: "Cancel stocktake?",
              description: `Finish the count at ${stocktake.location_name} and unlock the location without adjusting stock.`,
              primaryText: "Cancel stocktake",
              danger: true,
              secondaryText: "Keep stocktake",
              onSubmit: handleCancel,
            })}>
              Cancel stocktake
            </Button>
            <Button kind="secondary" disabled={busy} onClick={() => void handleFinish("pause")}>
              Pause
            </Button>
            <Button disabled={busy} renderIcon={Checkmark} onClick={(event) => confirm(event.currentTarget, {
              heading: "Complete stocktake?",
              description: `Post the counted differences to inventory at ${stocktake.location_name} and unlock the location.`,
              primaryText: "Complete & Adjust",
              onSubmit: () => handleFinish("complete"),
            })}>
              Complete & Adjust
            </Button>
          </div>
        ) : null}
      </div>

      <InlineNotification
        kind="warning"
        title="Location locked"
        subtitle={`${stocktake.location_name} is locked for inventory movements until this stocktake is completed or cancelled.`}
        hideCloseButton
        lowContrast
      />

      {canMutate ? (
        <div
          style={{
            display: "flex",
            gap: "1rem",
            alignItems: "flex-end",
            maxWidth: "32rem",
          }}
        >
          <div style={{ flex: 1 }}>
            <TextInput
              id="stocktake-barcode"
              labelText="Search / barcode"
              placeholder="Scan or type our barcode"
              value={barcode}
              onChange={(event) => setBarcode(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void handleLookup();
                }
              }}
            />
          </div>
          <Button disabled={lookingUp || !barcode.trim()} onClick={() => void handleLookup()}>
            Lookup
          </Button>
        </div>
      ) : null}

      <StocktakeLinesTable
        rows={stocktake.lines}
        summary={
          <p className="cds--type-body-01">
            {countedCount} counted, {stocktake.lines.length - countedCount} pending
          </p>
        }
        context={{
          drafts,
          skuIds,
          categories,
          canMutate,
          busy,
          onDraftChange: setDraftValue,
          onCountedBlur: (lineId) => void saveLine(lineId),
        }}
      />
    </Stack>
  );
}
