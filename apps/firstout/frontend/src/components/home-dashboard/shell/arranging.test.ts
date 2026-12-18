import { describe, expect, it } from "vitest";

import type { Size, WidgetKey } from "../contract";
import { addAtSlot, arrowIndex, bestIndex, bestSize, rectOf, type Grid } from "./drop";
import { holes, insert, pack, type Item, type Mode } from "./pack";

const KEYS: WidgetKey[] = ["to-order", "running-low", "arriving", "sales", "categories", "locations", "best-sellers", "orders", "stock-age", "owed", "bills", "cash"];
const page = (...sizes: Size[]): Item[] => sizes.map((size, i) => ({ key: KEYS[i], size }));
const at = (items: Item[], mode: Mode, phoneRows?: (key: WidgetKey) => number | undefined) =>
  [...pack(items, mode, phoneRows).values()].map(({ c, r, w, h }) => [c, r, w, h]);
/** 1200px wide, no scaling: a column is (1200 - 11 * 16) / 12 px. */
const wide: Grid = { left: 0, top: 0, width: 1200, gap: 16, rowH: 160, mode: "wide" };

describe("packing", () => {
  it("lays m and l cards out row by row on the wide page", () => {
    expect(at(page("m", "m", "l", "m", "m"), "wide")).toEqual([[0, 0, 6, 2], [6, 0, 6, 2], [0, 2, 12, 2], [0, 4, 6, 2], [6, 4, 6, 2]]);
  });

  it("fills the upper then the lower half beside an m with small cards", () => {
    expect(at(page("m", "s", "s", "s", "s"), "wide")).toEqual([[0, 0, 6, 2], [6, 0, 3, 1], [9, 0, 3, 1], [6, 1, 3, 1], [9, 1, 3, 1]]);
  });

  it("starts an m on a two-row band, never half a row down beside small cards", () => {
    expect(at(page("s", "s", "s", "s", "s", "m"), "wide")).toEqual([[0, 0, 3, 1], [3, 0, 3, 1], [6, 0, 3, 1], [9, 0, 3, 1], [0, 1, 3, 1], [0, 2, 6, 2]]);
  });

  it("puts charts straight under a row of four small cards", () => {
    const boxes = pack(page("s", "s", "s", "s", "m", "m", "l"), "wide");
    expect([...boxes.values()].slice(4).map(({ c, r }) => [c, r])).toEqual([[0, 1], [6, 1], [0, 3]]);
    expect(holes(boxes, "wide")).toEqual([]);
  });

  it("never moves a card back before an earlier one, so an l after an m leaves a gap", () => {
    const boxes = pack(page("m", "l", "m"), "wide");
    expect([...boxes.values()].map(({ c, r }) => [c, r])).toEqual([[0, 0], [0, 2], [0, 4]]);
    expect(holes(boxes, "wide")).toEqual([{ c: 6, r: 0, w: 6, h: 2 }, { c: 6, r: 4, w: 6, h: 2 }]);
  });

  it("gives m and l the full width on a tablet, and two columns on a phone with taller lists", () => {
    expect(at(page("m", "l", "s", "s", "s"), "mid")).toEqual([[0, 0, 6, 2], [0, 2, 6, 2], [0, 4, 3, 1], [3, 4, 3, 1], [0, 5, 3, 1]]);
    expect(at(page("m", "l", "s", "s"), "narrow", (key) => (key === "to-order" ? 3 : undefined))).toEqual([[0, 0, 2, 3], [0, 3, 2, 2], [0, 5, 1, 1], [1, 5, 1, 1]]);
    expect(at(page("l", "s"), "list")).toEqual([[0, 0, 2, 1], [0, 1, 2, 1]]);
  });
});

describe("drop target", () => {
  const four = page("m", "m", "m", "m");
  const card: Item = { key: "cash", size: "m" };

  it("lands a card where it is dropped", () => {
    for (let k = 0; k <= four.length; k++) {
      const spot = rectOf(insert(four, k, card), card.key, wide);
      expect(bestIndex(four, card, spot.cx, spot.cy, null, wide)).toBe(k);
    }
  });

  it("keeps its spot until another one wins clearly, so the placeholder never flips back and forth", () => {
    const a = rectOf(insert(four, 1, card), card.key, wide);
    const b = rectOf(insert(four, 2, card), card.key, wide);
    const middle = { x: (a.cx + b.cx) / 2, y: (a.cy + b.cy) / 2 };
    expect(bestIndex(four, card, middle.x, middle.y, 1, wide)).toBe(1);
    expect(bestIndex(four, card, middle.x, middle.y, 2, wide)).toBe(2);
    expect(bestIndex(four, card, b.cx, b.cy, 1, wide)).toBe(2);
    // A spot found is the spot kept, wherever the pointer stops.
    for (let x = 0; x <= 1200; x += 50) for (let y = 0; y <= 1100; y += 50) {
      const k = bestIndex(four, card, x, y, null, wide);
      expect(bestIndex(four, card, x, y, k, wide)).toBe(k);
    }
  });

  it("puts a small card beside an m when dropped there", () => {
    const small: Item = { key: "cash", size: "s" };
    const spot = { x: 6.5 * (1200 / 12), y: 80 }; // top right quarter beside the first m
    const k = bestIndex(page("m", "m"), small, spot.x + 100, spot.y, null, wide);
    expect(pack(insert(page("m", "m"), k, small), "wide").get("cash")).toMatchObject({ c: 6, r: 0, w: 3, h: 1 });
  });

  it("picks the size the edge is stretched to, and keeps it for a small stretch", () => {
    const m = rectOf(four, "to-order", wide);
    expect(bestSize(four, "to-order", ["s", "m", "l"], "m", m.w + 40, null, wide)).toBe("m");
    expect(bestSize(four, "to-order", ["s", "m", "l"], "m", m.w * 2, null, wide)).toBe("l");
    expect(bestSize(four, "to-order", ["s", "m", "l"], "m", m.w / 2, m.h / 2, wide)).toBe("s");
    expect(bestSize(four, "to-order", ["m"], "m", m.w * 2, null, wide)).toBe("m");
  });

  it("moves with the arrow keys to the spot beside, above or below, and stops at the ends", () => {
    const base = four.slice(1);
    const first = four[0];
    expect(arrowIndex(base, first, 0, "ArrowLeft", wide)).toBe(0);
    expect(arrowIndex(base, first, 0, "ArrowRight", wide)).toBe(1);
    expect(arrowIndex(base, first, 0, "ArrowDown", wide)).toBe(2);
    expect(arrowIndex(base, first, 2, "ArrowUp", wide)).toBe(0);
    expect(arrowIndex(base, first, 3, "ArrowDown", wide)).toBe(3);
    expect(arrowIndex(base, first, 0, "ArrowDown", { ...wide, mode: "mid", width: 600 })).toBe(1);
  });

  it("adds a widget at the empty slot that was picked", () => {
    const order = page("m", "l");
    const [slot] = holes(pack(order, "wide"), "wide");
    expect(slot).toEqual({ c: 6, r: 0, w: 6, h: 2 });
    expect(addAtSlot(order, card, slot, "wide").map((i) => i.key)).toEqual(["to-order", "cash", "running-low"]);
  });
});
