import type { DimensionsCm, MedusaVariant, StoreProduct } from "./medusa";

type Axis = "width" | "depth" | "height" | "diameter" | "length";
export type Measurement = { axis: Axis; value: number; unit: "cm" | "mm" };

function positive(value: number | null | undefined): value is number {
  return typeof value === "number" && Number.isFinite(value) && value > 0;
}

const measuredAxes = ["diameter", "width", "depth", "height"] as const;
export type ComponentDimensions = { label: string } & Partial<DimensionsCm>;

export function centimetreMeasurements(dimensions: Partial<DimensionsCm>): Measurement[] {
  return measuredAxes.flatMap(axis => {
    const value = dimensions[axis];
    return positive(value) ? [{ axis, value, unit: "cm" as const }] : [];
  });
}

/** Only the component label and its verified, positive axes belong in the public product. */
export function publicComponentDimensions(value: unknown): ComponentDimensions[] {
  if (!Array.isArray(value)) return [];
  return value.flatMap(component => {
    if (!component || typeof component.label !== "string") return [];
    const label = component.label.trim();
    const axes = centimetreMeasurements(component);
    if (!label || !axes.length) return [];
    return [{ label, ...Object.fromEntries(axes.map(({ axis, value }) => [axis, value])) }];
  });
}

/** Older records publish a full L × W × H tuple. Keep its axes and units as supplied. */
function legacyValues(product: StoreProduct, variant?: MedusaVariant) {
  // A grouped product may carry the default SKU's dimensions. Each sibling needs its own tuple.
  const shared = product.variants.length <= 1 ? product : undefined;
  const length = variant?.length ?? shared?.length;
  const width = variant?.width ?? shared?.width;
  const height = variant?.height ?? shared?.height;
  if (!positive(length) || !positive(width) || !positive(height)) return null;
  return { length, width, height };
}

export function publishedDimensions(product: StoreProduct, variant?: MedusaVariant): Measurement[] {
  if (variant?.metadata?.component_dimensions_cm?.length) return [];
  const measured = variant?.metadata?.dimensions_cm;
  if (measured) return centimetreMeasurements(measured);
  const unit = product.metadata?.dimension_unit;
  if (unit !== "cm" && unit !== "mm") return [];
  const legacy = legacyValues(product, variant);
  return legacy ? [
    { axis: "length", value: legacy.length, unit },
    { axis: "width", value: legacy.width, unit },
    { axis: "height", value: legacy.height, unit },
  ] : [];
}

/** Preserve the old visible size text when its unit cannot support a measurement guide. */
export function unqualifiedLegacySize(product: StoreProduct, variant?: MedusaVariant): string | null {
  const unit = product.metadata?.dimension_unit;
  if (variant?.metadata?.component_dimensions_cm?.length || variant?.metadata?.dimensions_cm || unit === "cm" || unit === "mm") return null;
  const legacy = legacyValues(product, variant);
  return legacy ? [Object.values(legacy).join(" × "), unit].filter(Boolean).join(" ") : null;
}
