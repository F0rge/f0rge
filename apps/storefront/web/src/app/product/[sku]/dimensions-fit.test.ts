import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { MedusaVariant, StoreProduct } from "@/lib/medusa";
import { publishedDimensions, unqualifiedLegacySize } from "@/lib/product-dimensions";
import { DimensionsFit } from "./dimensions-fit";

const product: StoreProduct = {
  id: "table", handle: "table", title: "Table", description: null, variants: [],
  metadata: { dimension_unit: "mm" }, length: 1000, width: 800, height: 700,
};
const variant: MedusaVariant = {
  id: "round", sku: "round",
  metadata: { dimensions_cm: { diameter: 150, height: 76, width: null, depth: null } },
};

function render(piece: StoreProduct, selected: MedusaVariant, gallery: string[] = []) {
  return renderToStaticMarkup(createElement(DimensionsFit, {
    title: piece.title, gallery, sku: selected.sku, measurements: publishedDimensions(piece, selected), components: selected.metadata?.component_dimensions_cm,
  }));
}

describe("product fit measurement fallbacks", () => {
  it("keeps a round variant's facts when its studio photo is unavailable", () => {
    const html = render(product, variant);
    expect(html).toContain("<dt>Diameter</dt><dd>150 cm</dd>");
    expect(html).toContain("<dt>Height</dt><dd>76 cm</dd>");
    expect(html).toContain("<dt>Calculated circumference</dt><dd>≈ 471.2 cm</dd>");
    expect(html).not.toContain("<figure");
    expect(html).not.toContain("Width");
  });

  it("renders every SKU measurement as labelled HTML alongside a calibrated photo", () => {
    const selected = {
      ...variant, sku: "P62131X2",
      metadata: { dimensions_cm: { width: 47, depth: 60, height: 91, diameter: null } },
    };
    const photo = "https://medusa.firstout.co.za/static/1795356279004-firstout-9a240afe-0c94-4213-92c5-23c32a57488d-1.jpg";
    const html = render(product, selected, [photo]);
    expect(html).toContain("<figure");
    expect(html).toContain('aria-label="Measurements for SKU P62131X2"');
    expect(html).toContain("<dt>Width</dt><dd>47 cm</dd>");
    expect(html).toContain("<dt>Depth</dt><dd>60 cm</dd>");
    expect(html).toContain("<dt>Height</dt><dd>91 cm</dd>");
  });

  it.each([
    ["P20326", 232, "1796574907765-firstout-3b81542c-0440-46f9-8192-1aa52781d2eb-1.jpg"],
    ["P20327", 188, "1796574910680-firstout-a2d3f4d1-7a44-4aa2-9479-72f4d358183f-1.jpg"],
    ["P20328", 232, "1796574909664-firstout-7740f05e-1db8-44f9-b415-722ef66b9740-1.jpg"],
    ["P20329", 188, "1796574911688-firstout-c2881eab-48da-49e7-a9be-865f3899bea4-1.jpg"],
  ])("renders the Kidman guide for %s using its selected gallery", (sku, width, file) => {
    const selected = { ...variant, sku, metadata: { dimensions_cm: { width, depth: 101, height: 78, diameter: null } } };
    const photo = `https://medusa.firstout.co.za/static/${file}`;
    const html = render({ ...product, title: "Kidman" }, selected, [photo]);
    expect(html).toContain('aria-label="Kidman with measurement guides"');
    expect(html).toContain(`href="${photo}"`);
    expect(html).toContain(`Width ${width} cm`);
    expect(html).toContain("<dt>Depth</dt><dd>101 cm</dd>");
  });

  it("draws the Zendaya recliner guides alongside the verified measurements for other modules", () => {
    const selected = { ...variant, sku: "P20331PC6", metadata: { component_dimensions_cm: [
      { label: "Left power recliner (raised headrest)", width: 94, depth: 105.5, height: 98.5 },
      { label: "Console", width: 33, height: 66 },
      { label: "Right power recliner (raised headrest)", width: 94, depth: 105.5, height: 98.5 },
    ] } };
    const photo = "https://medusa.firstout.co.za/static/1796574912386-firstout-3af50915-d707-4ef8-b214-56ffeaf2871a-1.jpg";
    const [left, consoleSection, right] = render({ ...product, title: "Zendaya" }, selected, [photo]).split("<section").slice(1);
    expect(left).toContain("Left power recliner (raised headrest) with measurement guides");
    expect(right).toContain("Right power recliner (raised headrest) with measurement guides");
    expect(right).toContain("<dt>Height</dt><dd>98.5 cm</dd>");
    expect(consoleSection).toContain("<dt>Width</dt><dd>33 cm</dd>");
    expect(consoleSection).not.toContain("<dt>Depth</dt>");
    expect(consoleSection).not.toContain("<figure");
  });

  it("uses only positive measurements published for this variant", () => {
    const partial = { ...variant, metadata: { dimensions_cm: { diameter: 0, height: 72, width: Infinity, depth: -1 } } };
    expect(publishedDimensions(product, partial)).toEqual([{ axis: "height", value: 72, unit: "cm" }]);
    const empty = { ...variant, metadata: { dimensions_cm: { diameter: null, height: NaN, width: null, depth: null } } };
    expect(render(product, empty)).toBe("");
  });

  it("draws each calibrated set component using its own measurements and studio crop", () => {
    const selected = { ...variant, sku: "P62726PC6", metadata: { component_dimensions_cm: [
      { label: "Smaller table", diameter: 50, height: 42 },
      { label: "Larger table", diameter: 90, height: 36 },
    ] } };
    const photo = "https://medusa.firstout.co.za/static/1795961117832-firstout-edc3c004-3168-429f-a054-4c0d41c653fd-1.jpg";
    const html = render(product, selected, [photo]);
    const sections = html.split("<section").slice(1);
    expect(sections).toHaveLength(2);
    expect(sections[0]).toContain("Smaller table with measurement guides");
    expect(sections[0]).toContain("Diameter 50 cm");
    expect(sections[0]).toContain('viewBox="678 263 416 395"');
    expect(sections[1]).toContain("Larger table with measurement guides");
    expect(sections[1]).toContain("Diameter 90 cm");
    expect(sections[1]).toContain('viewBox="104 258 632 423"');
    const changed = render(product, selected, [photo.replace("-1.jpg", "-2.jpg")]);
    expect(changed).not.toContain("<figure");
    expect(changed).toContain("Measurements for Smaller table");
  });

  it("shows each part of a set with its own units and omits the legacy size for the whole set", () => {
    const selected = { ...variant, metadata: {
      dimensions_cm: { width: 130, height: 32, depth: 40, diameter: null },
      component_dimensions_cm: [{ label: "Higher table", width: 130, height: 40 }, { label: "Lower table", height: 32 }],
    } };
    const markup = render(product, selected);
    expect(markup).toContain("2 pieces");
    expect(markup).toContain('aria-label="Measurements for Higher table"');
    expect(markup).toContain('aria-label="Measurements for Lower table"');
    expect(markup).toContain("<dt>Height</dt><dd>40 cm</dd>");
    expect(markup).toContain("<dt>Height</dt><dd>32 cm</dd>");
    expect(markup).not.toContain("<dt>Depth</dt>");
    expect(publishedDimensions(product, selected)).toEqual([]);
    expect(unqualifiedLegacySize(product, selected)).toBeNull();
  });

  it("retains complete legacy dimensions with their original axis order and unit", () => {
    const legacy = { ...variant, metadata: null, width: 750 };
    const html = render(product, legacy);
    expect(html).toContain("<dt>Length</dt><dd>1000 mm</dd>");
    expect(html).toContain("<dt>Width</dt><dd>750 mm</dd>");
    expect(html).toContain("<dt>Height</dt><dd>700 mm</dd>");
    expect(unqualifiedLegacySize(product, legacy)).toBeNull();
    const unknownUnit = { ...product, metadata: null };
    expect(render(unknownUnit, legacy)).toBe("");
    expect(unqualifiedLegacySize(unknownUnit, legacy)).toBe("1000 × 750 × 700");
    expect(unqualifiedLegacySize({ ...unknownUnit, length: null }, legacy)).toBeNull();
  });
});
