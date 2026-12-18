// Where a dragged, stretched or keyboard-moved card goes. Pure: the grid comes in as numbers, so tests need no DOM.
import type { Size } from "../contract";
import { COLS, insert, pack, type Item, type Mode, type PhoneRows } from "./pack";

/** The grid as drawn on screen, in screen pixels (already scaled while the library is open). */
export interface Grid { left: number; top: number; width: number; gap: number; rowH: number; mode: Mode; phoneRows?: PhoneRows }

/** Pixels a new spot must win by before the placeholder moves, so nothing flickers between two spots. */
export const HYSTERESIS = 24;

/** Where `key` is drawn when the page is `list`. */
export function rectOf(list: Item[], key: Item["key"], g: Grid) {
  const C = COLS[g.mode];
  const cw = (g.width - g.gap * (C - 1)) / C;
  const b = pack(list, g.mode, g.phoneRows).get(key)!;
  const x = g.left + b.c * (cw + g.gap), y = g.top + b.r * (g.rowH + g.gap);
  const w = b.w * cw + (b.w - 1) * g.gap, h = b.h * g.rowH + (b.h - 1) * g.gap;
  return { x, y, w, h, cx: x + w / 2, cy: y + h / 2 };
}

/**
 * The index in `base` (the page without the card) whose settled spot is nearest (cx, cy). With `current`, the card stays
 * where it is unless another spot is nearer by HYSTERESIS.
 */
export function bestIndex(base: Item[], item: Item, cx: number, cy: number, current: number | null, g: Grid) {
  let best = 0, bestD = Infinity, curD = Infinity;
  for (let k = 0; k <= base.length; k++) {
    const r = rectOf(insert(base, k, item), item.key, g);
    const d = Math.hypot(r.cx - cx, r.cy - cy);
    if (d < bestD - 0.5) { best = k; bestD = d; }
    if (k === current) curD = d;
  }
  return current !== null && curD - bestD < HYSTERESIS ? current : best;
}

/**
 * The size whose width (and height, when stretched from the corner) is nearest what the pointer stretched the card to.
 * `current` until another size clearly wins.
 */
export function bestSize(from: Item[], key: Item["key"], sizes: Size[], current: Size, width: number, height: number | null, g: Grid): Size {
  let best = current, bestD = Infinity, curD = Infinity;
  for (const s of sizes) {
    const r = rectOf(from.map((i) => (i.key === key ? { ...i, size: s } : i)), key, g);
    const d = Math.abs(r.w - width) + (height === null ? 0 : Math.abs(r.h - height));
    if (d < bestD) { best = s; bestD = d; }
    if (s === current) curD = d;
  }
  return best === current || curD - bestD < HYSTERESIS ? current : best;
}

/** Left and right step through the order; up and down go to the spot above or below, else one step. Clamped. */
export function arrowIndex(base: Item[], item: Item, k: number, arrow: "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown", g: Grid) {
  let next = k;
  if (arrow === "ArrowLeft") next--;
  else if (arrow === "ArrowRight") next++;
  else {
    const up = arrow === "ArrowUp";
    const r = rectOf(insert(base, k, item), item.key, g);
    const near = bestIndex(base, item, r.cx, r.cy + (up ? -1 : 1) * (r.h + g.gap), null, g);
    next = near !== k ? near : k + (up ? -1 : 1);
  }
  return Math.max(0, Math.min(base.length, next));
}

/** The page with `item` added at the index that puts it nearest an empty slot (column, row). */
export function addAtSlot(order: Item[], item: Item, slot: { c: number; r: number }, mode: Mode, phoneRows?: PhoneRows) {
  let best = Infinity, next = [...order, item];
  for (let k = 0; k <= order.length; k++) {
    const list = insert(order, k, item);
    const b = pack(list, mode, phoneRows).get(item.key)!;
    const d = Math.hypot(b.c - slot.c, b.r - slot.r);
    if (d < best) { best = d; next = list; }
  }
  return next;
}
