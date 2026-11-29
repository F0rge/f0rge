import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { MedusaVariant } from "@/lib/medusa";
import { VariantLinks } from "./variant-links";

const path = "/product/group";
const variants: MedusaVariant[] = ["Blue", "Grey"].flatMap((colour) =>
  ["Small", "Large"].map((size) => ({
    id: `${colour}/${size}`, sku: `${colour}-${size}`,
    options: [
      { id: colour, option_id: "colour", value: colour },
      { id: size, option_id: "size", value: size },
    ],
  })));

describe("links to exact product variants", () => {
  it("renders a link for every actual combination in the initial HTML", () => {
    const html = renderToStaticMarkup(createElement(VariantLinks, { path, variants }));
    expect(html.match(/<a /g)).toHaveLength(4);
    expect(html).toContain(">View all SKUs</summary>");
    for (const variant of variants) {
      expect(html).toContain(`href="${path}?variant=${encodeURIComponent(variant.id)}"`);
      expect(html).toContain(`SKU ${variant.sku}</a>`);
    }
    expect(html).toContain(">Grey / Large · SKU Grey-Large</a>");
  });

  it("retains distinct SKU links when public option labels are absent", () => {
    const html = renderToStaticMarkup(createElement(VariantLinks, {
      path, variants: [{ id: "one", sku: "SKU1" }, { id: "two", sku: null, title: "Oak finish" }],
    }));
    expect(html).toContain(">SKU SKU1</a>");
    expect(html).toContain(">Oak finish</a>");
  });

  it("keeps a single-SKU page at its canonical address", () => {
    expect(renderToStaticMarkup(createElement(VariantLinks, { path, variants: [variants[0]] }))).toBe("");
  });
});
