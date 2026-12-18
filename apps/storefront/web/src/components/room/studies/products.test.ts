import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";
import type { StoreProduct } from "@/lib/medusa";
import { arrange } from "./arrangement.js";
import { viewpoints } from "./camera.js";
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
      name: "Maya · Grey", sku: "P62668X2", href: "/product/firstout-group-chair?variant=grey", photos: ["/grey.jpg"], measurements: [],
    }));
  });

  it("pairs verified measurements and images with the pictured variant only", async () => {
    const grey = { ...chair.variants[1], metadata: { dimensions_cm: { width: 52, height: null, depth: null, diameter: null } } };
    const catalogue = [{ ...chair, variants: [chair.variants[0], grey], images: [{ id: "2", url: "/cream.jpg" }] }];
    const { pictured } = await productStudies(table, Promise.resolve(catalogue));
    expect(pictured.companion?.photos).toEqual(["/grey.jpg"]);
    expect(pictured.companion?.measurements).toEqual([{ axis: "width", value: 52, unit: "cm" }]);
    expect(pictured.primary.measurements).toEqual([]);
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
    it(`provides the render gallery for ${design.sku}`, () => {
      const shots = ["day", "evening", "detail"];
      if (design.companion) shots.push("companion");
      for (const shot of shots) {
        const asset = new URL(`../../../../public/room/studies/${design.sku}/${shot}.webp`, import.meta.url);
        expect(readFileSync(asset).toString("ascii", 8, 12)).toBe("WEBP");
      }
    });
    it(`assembles ${design.sku} with finite bounds at floor level`, async () => {
      const models = await import(`./${design.sku.toLowerCase()}.js`);
      const layout = arrange(k, models, { design, companion: design.companion }, () => {});
      const { frames, furniture } = layout;
      const { pins, preset } = viewpoints(design, layout);
      const pieces = design.companion ? ["primary", "companion"] as const : ["primary"] as const;
      for (const piece of pieces) expect(frames[piece].containsPoint(pins[piece])).toBe(true);
      for (const aspect of [390 / 844, 1440 / 846]) {
        const plan = preset("plan", aspect);
        expect(plan.span).toBeGreaterThan(frames.room.max.z - frames.room.min.z);
        expect(plan.span! * aspect).toBeGreaterThan(frames.room.max.x - frames.room.min.x);
        for (const view of ["room", ...pieces] as const) {
          const full = preset(view, aspect);
          expect(full.distance).toBeGreaterThan(0);
          expect(full.target.toArray().every(Number.isFinite)).toBe(true);
          if (view === "room") continue;
          const detail = preset(view, aspect, true);
          expect(detail.distance).toBeLessThan(full.distance!);
          expect(frames[view].containsPoint(detail.target)).toBe(true);
        }
      }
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
