import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { assert, describe, expect, it } from "vitest";
import { materialSample } from "./material-samples";

describe("photographic material samples", () => {
  it("requires the exact published SKU, axis and value", () => {
    expect(materialSample("P20307PC3", "Size", "Sand Fabric")).toBeUndefined();
    expect(materialSample("P20307PC3", "Upholstery material", "Taupe Fabric")).toBeUndefined();
    expect(materialSample("P20307PC3", "Upholstery material", "Solo 451")).toBeUndefined();
    expect(materialSample(null, "Upholstery material", "Sand Fabric")).toBeUndefined();
    expect(materialSample("__proto__", "Upholstery", "Sand Fabric")).toBeUndefined();
  });

  it("uses the original Swank photograph for the same Solo fabric on Kidman", () => {
    const kidman = materialSample("P20307PC3", "Upholstery material", "Solo 111");
    const swank = materialSample("P20305", "Upholstery", "Sand Fabric");
    assert.isDefined(kidman);
    expect(kidman).toEqual(swank);
    expect(kidman.label).toBe("Sand Fabric");
    expect(kidman.swatch).toBe("/swatches/p20305-thumb.webp");
    expect(existsSync(fileURLToPath(new URL(`../../public${kidman.swatch}`, import.meta.url)))).toBe(true);
  });

  it("keeps the exact white upholstery material and shared frame information", () => {
    const sample = materialSample("P62132X2", "Upholstery", "White PU / silver frame");
    expect(sample).toMatchObject({
      kind: "material",
      label: "White Faux Leather",
      optionNote: "Silver frame",
      swatchSize: 144,
      swatch: "/swatches/p62132x2-thumb.webp",
    });
    expect(materialSample("P62132X2", "Upholstery", "White Faux Leather")).toEqual(sample);
  });

  it("maps Alexa's grey material to only its reviewed SKU and upholstery values", () => {
    const sample = materialSample("P62131X2", "Upholstery", "Light Grey Fabric");
    expect(sample).toMatchObject({ label: "Light Grey Fabric", kind: "material" });
    expect(materialSample("P62131X2", "Upholstery", "Light Grey")).toEqual(sample);
    expect(materialSample("P62131X2", "Upholstery", "Grey / silver frame")).toEqual(sample);
    expect(materialSample("P62132X2", "Upholstery", "Light Grey Fabric")).toBeUndefined();
  });
});
