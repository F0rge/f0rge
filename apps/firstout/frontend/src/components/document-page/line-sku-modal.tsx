"use client";

import { Modal, Stack, TextInput } from "@carbon/react";
import type { ReactNode } from "react";

import { CategoryPicker } from "@/components/catalogue-lists/category-picker";
import { useCategories, useMaterials } from "@/components/catalogue-lists/hooks";
import { MaterialPicker } from "@/components/catalogue-lists/material-picker";

import { DocumentNotice, textFields } from "./document-parts";

export type LineSkuDraft = {
  our_ref: string;
  our_barcode: string;
  name: string;
  design: string;
  category_id: string;
  subcategory_id: string;
  colour_name: string;
  main_material_id: string;
};

export const emptyLineSku: LineSkuDraft = {
  our_ref: "",
  our_barcode: "",
  name: "",
  design: "",
  category_id: "",
  subcategory_id: "",
  colour_name: "",
  main_material_id: "",
};

/** The fields both SKU routes take, trimmed. */
export function lineSkuPayload(draft: LineSkuDraft) {
  return {
    our_ref: draft.our_ref.trim(),
    our_barcode: draft.our_barcode.trim(),
    name: draft.name.trim(),
    design: draft.design.trim(),
    category_id: draft.category_id || null,
    subcategory_id: draft.subcategory_id || null,
    colour_name: draft.colour_name.trim() || null,
    main_material_id: draft.main_material_id || null,
  };
}

/** Create the SKU a supplier document's line names: from a pending purchase order or a proforma being read. */
export function LineSkuModal<T extends LineSkuDraft>({
  open, idPrefix, busy, disabled, draft, patch, errors, summariseErrors = false, barcodeHelp, colourLabel, colourHelp,
  otherMaterials, onClose, onSubmit, children,
}: {
  open: boolean;
  idPrefix: string;
  busy: boolean;
  disabled: boolean;
  draft: T;
  patch: (patch: Partial<T>) => void;
  errors: Record<string, string>;
  /** Also say above the pickers that some fields need attention. */
  summariseErrors?: boolean;
  barcodeHelp?: string;
  colourLabel: string;
  colourHelp: string;
  /** Left out where the API takes only the main material. */
  otherMaterials?: { ids: string[]; onChange: (ids: string[]) => void };
  onClose: () => void;
  onSubmit: () => void;
  children?: ReactNode;
}) {
  const categories = useCategories("all", open);
  const materials = useMaterials("all", open);
  const patchSku = patch as (patch: Partial<LineSkuDraft>) => void;
  const text = textFields<LineSkuDraft>(draft, patchSku);
  return (
    <Modal
      open={open}
      modalHeading="Create a SKU"
      primaryButtonText={busy ? "Saving…" : "Create SKU"}
      secondaryButtonText="Cancel"
      primaryButtonDisabled={disabled || busy}
      onRequestClose={onClose}
      onRequestSubmit={onSubmit}
    >
      <Stack gap={4}>
        <TextInput id={`${idPrefix}-ref`} labelText="Our ref" {...text("our_ref")} />
        <TextInput id={`${idPrefix}-barcode`} labelText="Our barcode" helperText={barcodeHelp} {...text("our_barcode")} />
        <TextInput id={`${idPrefix}-name`} labelText="Name" {...text("name")} />
        <TextInput id={`${idPrefix}-design`} labelText="Design" {...text("design")} />
        {summariseErrors && Object.keys(errors).length > 0 && (
          <DocumentNotice kind="error" title="Check the highlighted fields" />
        )}
        <CategoryPicker
          idPrefix={idPrefix}
          categories={categories.data?.categories}
          value={{ categoryId: draft.category_id, subcategoryId: draft.subcategory_id }}
          onChange={(next) => patchSku({ category_id: next.categoryId, subcategory_id: next.subcategoryId })}
          invalidText={{ category: errors.category_id ?? errors.category, subcategory: errors.subcategory_id }}
        />
        <TextInput
          id={`${idPrefix}-colour`}
          labelText={colourLabel}
          helperText={colourHelp}
          maxLength={64}
          invalid={Boolean(errors.colour_name)}
          invalidText={errors.colour_name}
          {...text("colour_name")}
        />
        <MaterialPicker
          idPrefix={idPrefix}
          materials={materials.data}
          value={{ mainId: draft.main_material_id, otherIds: otherMaterials?.ids ?? [] }}
          onChange={({ mainId, otherIds }) => {
            patchSku({ main_material_id: mainId });
            otherMaterials?.onChange(otherIds);
          }}
          invalidText={{ main: errors.main_material_id, others: errors.other_material_ids }}
          mainOnly={!otherMaterials}
        />
        {children}
      </Stack>
    </Modal>
  );
}
