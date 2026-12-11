"use client";

import {
  Button,
  ComboBox,
  InlineNotification,
  Modal,
  NumberInput,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  Tile,
} from "@carbon/react";
import { Add, TrashCan } from "@carbon/icons-react";
import { useEffect, useMemo, useState, type MutableRefObject } from "react";

import {
  ApiError,
  listSkuBom,
  replaceSkuBom,
  type Sku,
  type SkuLabel,
  type SkuBomLineWrite,
} from "@/lib/api";

type SkuBomEditorProps = {
  sku: Sku | null;
  skus: SkuLabel[];
  open: boolean;
  canMutate: boolean;
  onClose: () => void;
  onSaved: () => Promise<void>;
  onError: (message: string) => void;
  /** Modal (default) or embeddable section without modal chrome. */
  variant?: "modal" | "section";
  /** Section variant inside a card that owns Save: the card calls `save()` and hears about changes. */
  control?: MutableRefObject<{ save: () => Promise<void> } | null>;
  onDirtyChange?: (dirty: boolean) => void;
};

function skuItemToString(item: SkuLabel | null): string {
  if (!item) {
    return "";
  }
  return `${item.our_ref} — ${item.name}`;
}

function shouldFilterSku({
  item,
  itemToString,
  inputValue,
}: {
  item: SkuLabel;
  itemToString?: (item: SkuLabel | null) => string;
  inputValue: string | null;
}): boolean {
  if (!inputValue) {
    return true;
  }
  const haystack = (itemToString ?? skuItemToString)(item).toLowerCase();
  return haystack.includes(inputValue.toLowerCase());
}

function componentLabel(skus: SkuLabel[], id: string): string {
  const sku = skus.find((entry) => entry.id === id);
  return sku ? `${sku.our_ref} — ${sku.name}` : id;
}

/** Positive, at most 4 decimal places (fractional Cin7 components such as 0.5 m fabric). */
export function isValidBomQty(value: number | ""): value is number {
  return (
    typeof value === "number" &&
    Number.isFinite(value) &&
    value > 0 &&
    Math.abs(value * 10000 - Math.round(value * 10000)) < 1e-6
  );
}

export function SkuBomEditor({
  sku,
  skus,
  open,
  canMutate,
  onClose,
  onSaved,
  onError,
  variant = "modal",
  control,
  onDirtyChange,
}: SkuBomEditorProps) {
  const [lines, setLines] = useState<(SkuBomLineWrite & { qty: number })[]>([]);
  const [loaded, setLoaded] = useState<(SkuBomLineWrite & { qty: number })[]>([]);
  const [selectedSku, setSelectedSku] = useState<SkuLabel | null>(null);
  const [qty, setQty] = useState<number | "">(1);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);

  const editable = canMutate && !sku?.is_archived;

  const isActive = variant === "section" ? sku !== null : open && sku !== null;

  useEffect(() => {
    if (!isActive || !sku) {
      return;
    }
    let cancelled = false;
    setLoading(true);
    setLoadError(null);
    setSelectedSku(null);
    setQty(1);
    listSkuBom(sku.id)
      .then((rows) => {
        if (!cancelled) {
          const next = rows
            .filter((row) => row.component_sku_id !== sku.id)
            .map((row) => ({ component_sku_id: row.component_sku_id, qty: row.qty }));
          setLines(next);
          setLoaded(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setLines([]);
          setLoadError(err instanceof Error ? err.message : "Failed to load kit components.");
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [isActive, sku]);

  const usedIds = useMemo(() => new Set(lines.map((line) => line.component_sku_id)), [lines]);
  const skuOptions = useMemo(
    () => skus.filter((entry) => entry.id !== sku?.id && !usedIds.has(entry.id)),
    [skus, sku?.id, usedIds],
  );
  const qtyValid = isValidBomQty(qty);
  const linesValid = lines.every(
    (line) =>
      line.component_sku_id !== sku?.id && isValidBomQty(line.qty),
  );

  const dirty = JSON.stringify(lines) !== JSON.stringify(loaded);
  useEffect(() => onDirtyChange?.(dirty), [dirty, onDirtyChange]);

  function addLine() {
    if (!selectedSku || !qtyValid || selectedSku.id === sku?.id) {
      return;
    }
    setLines((prev) => [...prev, { component_sku_id: selectedSku.id, qty }]);
    setSelectedSku(null);
    setQty(1);
  }

  async function handleSave() {
    if (!sku || sku.is_archived || !canMutate || !linesValid || loading) {
      if (!linesValid) onError("Each quantity must be more than 0, with up to 4 decimals.");
      return;
    }
    setSaving(true);
    try {
      await replaceSkuBom(sku.id, { lines });
      await onSaved();
      if (variant === "modal") {
        onClose();
      }
    } catch (err) {
      if (err instanceof ApiError) {
        onError(err.message);
      } else {
        onError(err instanceof Error ? err.message : "Failed to save kit components.");
      }
    } finally {
      setSaving(false);
    }
  }

  // Every render: handleSave closes over the current lines.
  useEffect(() => {
    if (control) control.current = { save: handleSave };
  });

  const body = (
    <Stack gap={5}>
      <p className="cds--type-body-01">
        Virtual kit: stock and till consume these components. Sofa cartons belong on Cartons, not
        here.
      </p>
      {loadError ? (
        <InlineNotification
          kind="error"
          title="Error"
          subtitle={loadError}
          hideCloseButton
          lowContrast
        />
      ) : null}
      {loading ? <p className="cds--type-body-01">Loading components…</p> : null}
      {editable ? (
        <Stack gap={4}>
          <ComboBox
            id="kit-bom-sku"
            titleText="Component SKU"
            placeholder="Search catalogue…"
            items={skuOptions}
            itemToString={skuItemToString}
            shouldFilterItem={shouldFilterSku}
            selectedItem={selectedSku}
            onChange={({ selectedItem }) => setSelectedSku(selectedItem ?? null)}
            helperText="Archived products and the parent SKU are excluded."
            disabled={loading || saving}
          />
          <NumberInput
            id="kit-bom-qty"
            label="Qty"
            min={0.0001}
            step={0.5}
            allowEmpty
            value={qty}
            invalid={qty !== "" && !qtyValid}
            invalidText="Qty must be more than 0, up to 4 decimal places"
            onChange={(_event, { value }) => {
              setQty(value === "" ? "" : Number(value));
            }}
            disabled={loading || saving}
          />
          <Button
            kind="secondary"
            size="sm"
            renderIcon={Add}
            disabled={loading || saving || !selectedSku || !qtyValid}
            onClick={addLine}
          >
            Add component
          </Button>
        </Stack>
      ) : null}
      {lines.length === 0 && !loading ? (
        <p className="cds--type-body-01">No kit components.</p>
      ) : (
        <Table size="sm">
          <TableHead>
            <TableRow>
              <TableHeader>Component</TableHeader>
              <TableHeader>Qty</TableHeader>
              {editable ? <TableHeader> </TableHeader> : null}
            </TableRow>
          </TableHead>
          <TableBody>
            {lines.map((line) => (
              <TableRow key={line.component_sku_id}>
                <TableCell>{componentLabel(skus, line.component_sku_id)}</TableCell>
                <TableCell>{line.qty}</TableCell>
                {editable ? (
                  <TableCell>
                    <Button
                      kind="ghost"
                      size="sm"
                      hasIconOnly
                      iconDescription="Remove"
                      renderIcon={TrashCan}
                      disabled={saving}
                      onClick={() =>
                        setLines((prev) =>
                          prev.filter((entry) => entry.component_sku_id !== line.component_sku_id),
                        )
                      }
                    />
                  </TableCell>
                ) : null}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      {variant === "section" && editable && !control ? (
        <Button
          kind="primary"
          disabled={saving || loading || !linesValid}
          onClick={() => void handleSave()}
        >
          {saving ? "Saving…" : "Save kit"}
        </Button>
      ) : null}
    </Stack>
  );

  if (variant === "section") {
    if (!sku) {
      return null;
    }
    return control ? body : <Tile>{body}</Tile>;
  }

  return (
    <Modal
      open={open && sku !== null}
      modalHeading={sku ? `Kit components — ${sku.our_ref}` : "Kit components"}
      passiveModal={!editable}
      primaryButtonText={saving ? "Saving…" : "Save"}
      secondaryButtonText="Cancel"
      onRequestClose={onClose}
      onRequestSubmit={() => void handleSave()}
      primaryButtonDisabled={saving || loading || !linesValid}
      size="md"
    >
      {body}
    </Modal>
  );
}
