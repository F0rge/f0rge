// Where each card sits. Pure, so a drag can ask "where would it land at index k?" without the DOM.
import { CELLS, type HomeLayoutWidget, type WidgetKey } from "../contract";

/** list = a phone while customising: every card is one short row, so reordering is like a list. */
export type Mode = "wide" | "mid" | "narrow" | "list";
export type Item = HomeLayoutWidget;
export interface Box { key: WidgetKey; c: number; r: number; w: number; h: number }
export const COLS: Record<Mode, number> = { wide: 12, mid: 6, narrow: 2, list: 2 };
/** Rows an m or l card takes on a phone (WidgetDef.phoneRows). */
export type PhoneRows = (key: WidgetKey) => number | undefined;

/**
 * Sequential placement, like grid-auto-flow: row without dense. A cursor only moves forward, so a card never jumps back
 * above or before an earlier one and lands where it was dropped. Small cards beside an m fill the upper then lower half
 * of that 6x2 block. Cards keep the size people chose; gaps stay empty (an add slot while customising).
 */
export function pack(items: Item[], mode: Mode, phoneRows?: PhoneRows): Map<WidgetKey, Box> {
  const C = COLS[mode];
  if (mode === "list") return new Map(items.map((it, r) => [it.key, { key: it.key, c: 0, r, w: C, h: 1 }]));
  const taken: boolean[][] = [];
  const free = (r: number, c: number, w: number, h: number) => {
    for (let y = r; y < r + h; y++) for (let x = c; x < c + w; x++) if (taken[y]?.[x]) return false;
    return true;
  };
  const out = new Map<WidgetKey, Box>();
  const bands = new Set<number>();
  let row = 0, col = 0;
  for (const it of items) {
    const [w0, h0] = CELLS[it.size][mode];
    const w = Math.min(w0, C);
    const h = mode === "narrow" && it.size !== "s" ? phoneRows?.(it.key) ?? h0 : h0;
    // Cards start on their own grid (an m at column 1 or 7, an s on quarters), so edges line up down the page.
    const step = C % w === 0 ? w : 1;
    let r = row, c = Math.ceil(col / step) * step;
    // Two-row cards start on an empty row or beside another that starts there, so an m never sits half a row down
    // beside small cards, and a row of four small cards leaves no empty row under it.
    const tall = mode !== "narrow" && h === 2;
    const ok = (r: number, c: number) => c + w <= C && (!tall || bands.has(r) || !taken[r]?.some(Boolean)) && free(r, c, w, h);
    while (!ok(r, c)) { c += step; if (c + w > C) { c = 0; r++; } }
    for (let y = r; y < r + h; y++) for (let x = c; x < c + w; x++) (taken[y] ??= [])[x] = true;
    if (tall) bands.add(r);
    out.set(it.key, { key: it.key, c, r, w, h });
    row = r; col = c + w;
  }
  return out;
}

export const rowCount = (boxes: Map<WidgetKey, Box>) => Math.max(0, ...[...boxes.values()].map((b) => b.r + b.h));

/** Empty rectangles inside the packed rows (runs per row, merged down when they line up), for the add slots. */
export function holes(boxes: Map<WidgetKey, Box>, mode: Mode) {
  const C = COLS[mode];
  const rows = rowCount(boxes);
  const taken: boolean[][] = Array.from({ length: rows }, () => Array(C).fill(false));
  for (const b of boxes.values()) for (let y = b.r; y < b.r + b.h; y++) for (let x = b.c; x < b.c + b.w; x++) taken[y][x] = true;
  const out: { c: number; r: number; w: number; h: number }[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < C;) {
      if (taken[r][c]) { c++; continue; }
      let w = 0;
      while (c + w < C && !taken[r][c + w]) w++;
      const above = out.find((o) => o.c === c && o.w === w && o.r + o.h === r);
      if (above) above.h++; else out.push({ c, r, w, h: 1 });
      c += w;
    }
  }
  return out;
}

export const insert = (list: Item[], k: number, item: Item) => [...list.slice(0, k), item, ...list.slice(k)];
