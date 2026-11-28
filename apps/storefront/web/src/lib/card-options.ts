import type { ListedPiece, ListedVariant, StoreProduct } from "./medusa";
import { materialSample, type MaterialSample } from "./material-samples";
import { closestVariant, productVariantOptions, variantChoices } from "./product-variants";

type OptionKind = MaterialSample["kind"] | "size";
type CardValue = { id: string; label: string; swatchImage?: string };
export type CardAxis = { id: string; title: string; kind: OptionKind; values: CardValue[] };
export type CardOptionGroup = Omit<CardAxis, "values"> & {
  choices: (CardValue & { variantId: string; selected: boolean; swatch?: string })[];
};

function axisKind(title: string, samples: (MaterialSample | undefined)[]): OptionKind | undefined {
  if (samples[0] && samples.every((sample) => sample?.kind === samples[0]?.kind)) return samples[0].kind;
  if (/\bcolou?rs?\b/i.test(title)) return "colour";
  if (/\bfinish(?:es)?\b/i.test(title)) return "finish";
  if (/\bfabrics?\b/i.test(title)) return "fabric";
  if (/\b(?:materials?|upholstery)\b/i.test(title)) return "material";
  if (/\b(?:sizes?|dimensions?|length|width|height|diameter)\b/i.test(title)) return "size";
}

/** Keep the PDP's display order and reviewed sample names. Values absent from every SKU stay off the card. */
export function cardAxes(product: StoreProduct): CardAxis[] {
  const rows = product.variants.map((variant) => ({ variant, options: variantChoices(variant) }));
  return productVariantOptions(product).flatMap(({ id, title, availableValues }) => {
    const samples = availableValues.map((value) => {
      for (const { variant, options } of rows) {
        if (options[id] !== value) continue;
        const sample = materialSample(variant.sku, title, value);
        if (sample) return sample;
      }
    });
    const kind = axisKind(title, samples);
    if (!kind) return [];
    const values = availableValues.map((value, index) => ({
      id: value, label: samples[index]?.label ?? value, swatchImage: samples[index]?.swatch,
    }));
    return [{ id, title, kind, values }];
  });
}

/** Older catalogue entries can identify a finish by its SKU swatch without declaring a colour axis. */
export function legacyFinishAxis(product: StoreProduct, variants: ListedVariant[], axes: CardAxis[]): CardAxis | undefined {
  if (axes.some(({ kind }) => kind !== "size")) return;
  const groups = new Map<string, string[][]>();
  const sizeIds = new Set(axes.map(({ id }) => id));
  for (const [index, { swatch }] of variants.entries()) {
    if (!swatch) return;
    const variant = product.variants[index];
    const names = (variant.options ?? []).filter((option) =>
      !sizeIds.has(option.option_id || option.option?.id || "")).map(({ value }) => value);
    if (!sizeIds.size && !names.length && variant.title && variant.title !== variant.sku && variant.title !== "Default") names.push(variant.title);
    if (!names.length) return;
    const group = groups.get(swatch) ?? [];
    group.push(names);
    groups.set(swatch, group);
  }
  if (groups.size < 2) return;
  const values = [...groups].map(([id, rows]) => ({
    id, label: rows[0].filter((name) => rows.every((row) => row.includes(name))).join(" / "),
  }));
  if (values.some(({ label }) => !label) || new Set(values.map(({ label }) => label)).size !== values.length) return;
  return { id: "swatch_hex", title: "Finish", kind: "finish", values };
}

const availabilityRank = (variant: ListedVariant) => variant.availability === "in-stock" ? 0 : variant.availability === "made-to-order" ? 1 : 2;

export function cardOptionGroups(piece: ListedPiece, shown?: ListedVariant): CardOptionGroup[] {
  if (!piece.optionAxes.length) return [];
  // Among equally close combinations, prefer something orderable, then the cheaper SKU.
  const variants = [...piece.variants].sort((a, b) => availabilityRank(a) - availabilityRank(b) || (a.price ?? Infinity) - (b.price ?? Infinity));
  const colourAxes = piece.optionAxes.filter(({ kind }) => kind === "colour" || kind === "finish");
  return piece.optionAxes.map(({ id, title, kind, values }) => ({
    id, title, kind, choices: values.flatMap((value) => {
      const selected = shown?.options[id] === value.id;
      const target = selected ? shown : closestVariant(variants, shown?.options ?? {}, id, value.id, (variant) => variant.options);
      if (!target) return [];
      // swatch_hex is SKU-wide, so only use it when a single axis could own it.
      const swatch = colourAxes.length === 1 && colourAxes[0].id === id ? target.swatch ?? undefined : undefined;
      return [{ ...value, variantId: target.id, selected, swatch }];
    }),
  }));
}
