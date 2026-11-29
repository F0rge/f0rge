export type MaterialSample = {
  kind: "fabric" | "material" | "colour" | "finish";
  label: string;
  swatch: string;
  swatchSize: number;
  groupTitle?: string;
  optionNote?: string;
};

type Crop = {
  label: string;
  legacyValue?: string;
  previousLabel?: string;
  width: number;
  sourceSku?: string;
};

type SampleGroup = Pick<MaterialSample, "kind" | "groupTitle" | "optionNote"> & {
  axis: string;
  crops: Readonly<Record<string, Crop>>;
};

// The Kidman originals share one image. The Swank originals identify these exact Solo fabric codes.
const solo111: Crop = { label: "Sand Fabric", legacyValue: "Solo 111", width: 650, sourceSku: "P20305" };
const solo451: Crop = { label: "Taupe Fabric", legacyValue: "Solo 451", width: 395, sourceSku: "P20306" };

// Crops come from the source SKU's original Firstout catalogue photograph, before studio processing.
// The width describes the native square crop. Larger crops have dedicated 144 px swatches.
const groups: readonly SampleGroup[] = [
  {
    axis: "Upholstery",
    kind: "material",
    crops: {
      P20260: { label: "Smoke Grey Textured Fabric", legacyValue: "Grey / A0605200", width: 350 },
      P20261: { label: "Warm Taupe Textured Fabric", legacyValue: "Starry / A0605211", width: 350 },
    },
  },
  {
    axis: "Upholstery",
    kind: "material",
    crops: {
      P20262: { label: "Olive Grey Split Leather", legacyValue: "U777023 / split leather", width: 280 },
      P20265: { label: "Pebble Taupe Textured Fabric", legacyValue: "A0302910", width: 272 },
    },
  },
  {
    axis: "Upholstery",
    kind: "material",
    crops: {
      P20263: { label: "Espresso Fabric", legacyValue: "G0602120", width: 328 },
      P20264: { label: "Dove Grey Fabric", legacyValue: "Dove / A0303020", width: 345 },
    },
  },
  {
    axis: "Upholstery",
    kind: "colour",
    crops: {
      P20303: { label: "Heather Grey Fabric", legacyValue: "Milan 104", width: 510 },
      P20304: { label: "Ivory Fabric", legacyValue: "Ote Lisa 453", width: 101 },
    },
  },
  {
    axis: "Upholstery",
    kind: "fabric",
    crops: { P20305: solo111, P20306: solo451 },
  },
  {
    axis: "Upholstery material",
    kind: "fabric",
    crops: { P20307PC3: solo111, P20302PC3: solo451 },
  },
  {
    axis: "Frame finish",
    kind: "finish",
    crops: {
      P36409: { label: "Rose Gold", legacyValue: "Rose gold frame", width: 144 },
      P36410: { label: "Silver", legacyValue: "Grey / silver-tone frame", width: 143 },
    },
  },
  {
    axis: "Metal finish",
    kind: "finish",
    crops: {
      P61349: { label: "Silver", width: 154 },
      P61350: { label: "Gold", width: 111 },
    },
  },
  {
    axis: "Upholstery",
    kind: "material",
    groupTitle: "Upholstery material",
    optionNote: "Silver frame",
    crops: {
      P62131X2: { label: "Light Grey Fabric", legacyValue: "Grey / silver frame", previousLabel: "Light Grey", width: 204 },
      P62132X2: { label: "White Faux Leather", legacyValue: "White PU / silver frame", width: 194 },
      P62129X2: { label: "Navy Velvet", legacyValue: "Navy velvet / silver frame", width: 224 },
    },
  },
  {
    axis: "Upholstery material",
    kind: "material",
    crops: {
      P62673: { label: "Grey Faux Leather", legacyValue: "Grey PU", width: 390 },
      P62674: { label: "Grey Textured Fabric", legacyValue: "Grey fabric / AS1687-9", width: 390 },
    },
  },
  {
    axis: "Upholstery colour",
    kind: "colour",
    crops: {
      P62687PC4: { label: "Graphite Grey", legacyValue: "Grey / JES-564-16", width: 278 },
      P62686PC4: { label: "Antique Gold", legacyValue: "Gold / JES-564-42", width: 245 },
    },
  },
];

/** Accept exact previous labels during catalogue sync. Unreviewed options use their own labels. */
export function materialSample(
  sku: string | null | undefined,
  optionTitle: string,
  optionValue: string,
): MaterialSample | undefined {
  if (!sku) return undefined;
  const group = groups.find(({ axis, crops }) => axis === optionTitle && Object.hasOwn(crops, sku));
  const crop = group?.crops[sku];
  if (!group || !crop || ![crop.label, crop.legacyValue, crop.previousLabel].includes(optionValue)) return undefined;

  const prefix = `/swatches/${(crop.sourceSku ?? sku).toLowerCase()}`;
  const maxSwatchSize = 144;
  return {
    kind: group.kind,
    label: crop.label,
    swatch: crop.width > maxSwatchSize ? `${prefix}-thumb.webp` : `${prefix}.webp`,
    swatchSize: Math.min(crop.width, maxSwatchSize),
    groupTitle: group.groupTitle,
    optionNote: group.optionNote,
  };
}
