import { describe, expect, it, vi } from "vitest";
import type { StoreProduct } from "@/lib/medusa";
import { arrange } from "./arrangement.js";
import { designFor, designs } from "./designs";
import { kit } from "./kit.js";
import { materials } from "./materials.js";
import { productStudies } from "./products";

vi.mock("server-only", () => ({}));

const chair: StoreProduct = {
  id: "chair", handle: "firstout-group-chair", title: "Maya", description: null,
  variants: [
    { id: "other", sku: "other", title: "Cream" },
    { id: "grey", sku: "P62668X2", title: "Grey", images: [{ id: "1", url: "/grey.jpg" }] },
  ],
};
const table: StoreProduct = {
  ...chair, title: "Hamilton", handle: "firstout-hamilton", id: "hamilton",
  variants: [{ id: "pictured", sku: "P62698PC2" }],
};

describe("shoppable room availability", () => {
  it("uses the identical room from either product and links to the modelled finish only", async () => {
    const catalogue = Promise.resolve([chair, table]);
    const fromTable = await productStudies(table, catalogue);
    const fromChair = await productStudies(chair, catalogue);
    expect(fromChair.other).toBeUndefined();
    expect(fromChair.grey).toEqual(fromTable.pictured);
    expect(fromChair.grey.companion).toEqual(expect.objectContaining({
      name: "Maya · Grey", sku: "P62668X2", href: "/product/firstout-group-chair?variant=grey", photo: "/grey.jpg",
    }));
  });

  it("omits a missing accessory and never gives an orphaned accessory its own scene", async () => {
    const noProducts = Promise.resolve([]);
    expect((await productStudies(table, noProducts)).pictured.companion).toBeUndefined();
    expect(await productStudies(chair, noProducts)).toEqual({});
    expect(designFor("P61350")?.sku).toBe("P20329");
    expect(designFor("P61349")).toBeUndefined(); // Silver remains in the Delphine room.
    expect(designFor("P62674")?.sku).toBe("P20331PC6");
  });

  it("assigns every modelled SKU to one host", () => {
    const skus = designs.flatMap((design) => [design.sku, design.companion]).filter(Boolean);
    expect(new Set(skus).size).toBe(skus.length);
    expect(designs).toHaveLength(20); // The existing Delphine room has its own viewer.
    expect(designs.filter((d) => d.type === "bed")).toHaveLength(3);
    expect(designs.filter((d) => d.type === "round" || d.type === "dining")).toHaveLength(8);
  });
});

describe("catalogue geometry", () => {
  const k = kit(materials());
  for (const design of designs) {
    it(`assembles ${design.sku} with finite bounds at floor level`, async () => {
      const models = await import(`./${design.sku.toLowerCase()}.js`);
      const { frames, furniture } = arrange(k, models, { design, companion: design.companion }, () => {});
      const copies = "seats" in design ? design.seats : design.type === "bed" ? 2 : 1;
      expect(furniture.children).toHaveLength(1 + copies);
      expect(!!frames.companion).toBe(!!design.companion);
      for (const bounds of Object.values(frames)) {
        if (!bounds) continue;
        expect(bounds.min.y).toBeCloseTo(0, 3);
        for (const axis of ["x", "y", "z"]) {
          const length = bounds.max[axis] - bounds.min[axis];
          expect(length).toBeGreaterThan(.1);
          expect(length).toBeLessThan(7);
        }
      }
    });
  }
});
