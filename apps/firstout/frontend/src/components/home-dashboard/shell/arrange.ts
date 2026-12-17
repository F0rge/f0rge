"use client";
// Arranging by hand: pointer (mouse, pen, touch) and keyboard gestures, and the motion that shows what moved.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import type { Size, WidgetKey } from "../contract";
import { arrowIndex, bestIndex, bestSize, type Grid } from "./drop";
import { insert, type Item, type Mode, type PhoneRows } from "./pack";

export const SIZE_NAME: Record<Size, string> = { s: "Small", m: "Medium", l: "Large" };
export const ROW_PX: Record<"list" | "grid", number> = { list: 64, grid: 160 }; // 4rem and 10rem
export const GAP_PX = 16;
const EDGE = 64; // px from the top or bottom of the page where dragging scrolls it
export const reduced = () => typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const sameOrder = (a: Item[], b: Item[]) => a.length === b.length && a.every((x, i) => x.key === b[i].key && x.size === b[i].size);

/** FLIP: everything carrying data-flip slides from where it was when `capture` was last called. */
export function useFlip(root: RefObject<HTMLElement | null>, scale: number) {
  const from = useRef<Map<string, DOMRect> | null>(null);
  /** The card just dropped: it settles with a small lift. */
  const settle = useRef<string | null>(null);
  /** Call before a change is drawn; `dropped` is the card that settles. */
  const capture = (dropped?: WidgetKey) => {
    settle.current = dropped ?? null;
    const map = new Map<string, DOMRect>();
    root.current?.querySelectorAll<HTMLElement>("[data-flip]").forEach((el) => map.set(el.dataset.flip!, el.getBoundingClientRect()));
    from.current = map;
  };
  useLayoutEffect(() => {
    const before = from.current;
    if (!before) return;
    from.current = null;
    const fast = reduced();
    root.current?.querySelectorAll<HTMLElement>("[data-grid] [data-flip]").forEach((el) => {
      const key = el.dataset.flip!;
      if (el.dataset.lifted) return;
      const was = before.get(key);
      el.getAnimations().forEach((a) => a.cancel());
      if (!was || fast) return;
      const now = el.getBoundingClientRect();
      const dx = (was.left - now.left) / scale, dy = (was.top - now.top) / scale;
      const sx = was.width / now.width, sy = was.height / now.height;
      const lift = settle.current === key ? 1.02 : 1;
      if (Math.abs(dx) < 1 && Math.abs(dy) < 1 && Math.abs(sx - 1) < 0.01 && Math.abs(sy - 1) < 0.01 && lift === 1) return;
      el.animate([
        { transformOrigin: "0 0", transform: `translate(${dx}px, ${dy}px) scale(${sx * lift}, ${sy * lift})` },
        { transformOrigin: "0 0", transform: "none" },
      ], { duration: 200, easing: "cubic-bezier(0.2, 0, 0.38, 0.9)" });
    });
    settle.current = null;
  });
  return capture;
}

interface Gesture {
  kind: "move" | "new" | "resize" | "key";
  key: WidgetKey;
  pointerId?: number;
  el?: HTMLElement;
  /** Started on the page at rest: a long press lifts the card and starts customising. */
  rest?: boolean;
  corner?: boolean;
  hold: number;
  timer?: number;
  started: boolean;
  sx: number; sy: number; x: number; y: number;
  gx: number; gy: number; w: number; h: number;
  /** Where the lifted card sits in the grid's own (unscaled) space when the drag starts. */
  lx: number; ly: number;
  from: Item[];
  target: Item[] | null;
  k: number | null;
}
export type Lifted = { key: WidgetKey; kind: Gesture["kind"]; left: number; top: number; w: number; h: number; origin?: string };

export interface Page { order: Item[]; mode: Mode; scale: number }

/**
 * Drag to move, drag the edge or corner to resize, drag in from the library, or Space and the arrows. While a gesture runs
 * the page shows `preview`; nothing is saved until it ends, then `onChange` gets the new order (or `onAdd` for a new card).
 */
export function useArranging({ root, grid, page, title, sizes, sizeOf, phoneRows, announce, capture, focus, onChange, onAdd, onLiftAtRest }: {
  root: RefObject<HTMLElement | null>;
  grid: RefObject<HTMLElement | null>;
  page: Page;
  title: (key: WidgetKey) => string;
  sizes: (key: WidgetKey) => Size[];
  sizeOf: (key: WidgetKey) => Size;
  phoneRows: PhoneRows;
  announce: (text: string) => void;
  capture: (dropped?: WidgetKey) => void;
  focus: (selector: string) => void;
  onChange: (next: Item[]) => void;
  onAdd: (next: Item[], key: WidgetKey, before: Item[]) => void;
  onLiftAtRest: () => void;
}) {
  const [preview, setPreview] = useState<Item[] | null>(null);
  const [lifted, setLifted] = useState<Lifted | null>(null);
  const ghostRef = useRef<HTMLDivElement>(null);
  const gesture = useRef<Gesture | null>(null);
  const live = useRef(page);

  const position = (list: Item[], key: WidgetKey) => `${title(key)}, position ${list.findIndex((i) => i.key === key) + 1} of ${list.length}`;
  function geometry(): Grid {
    const { mode, scale } = live.current;
    const r = grid.current!.getBoundingClientRect();
    return { left: r.left, top: r.top, width: r.width, gap: GAP_PX * scale, rowH: ROW_PX[mode === "list" ? "list" : "grid"] * scale, mode, phoneRows };
  }
  const show = (next: Item[]) => { capture(); setPreview(next); };

  // Window listeners need one identity for their whole life; they call this render's functions through a ref.
  const latest = useRef<{ onMove: (e: PointerEvent) => void; onUp: (e: PointerEvent) => void; onCancel: (e: PointerEvent) => void; onEscape: (e: KeyboardEvent) => void } | null>(null);
  const listeners = useMemo(() => ({
    pointermove: (e: PointerEvent) => latest.current?.onMove(e),
    pointerup: (e: PointerEvent) => latest.current?.onUp(e),
    pointercancel: (e: PointerEvent) => latest.current?.onCancel(e),
    keydown: (e: KeyboardEvent) => latest.current?.onEscape(e),
    contextmenu: (e: Event) => { if (gesture.current) e.preventDefault(); },
    touchmove: (e: TouchEvent) => { if (gesture.current?.started) e.preventDefault(); },
  }), []);
  function listen(on: boolean) {
    const { pointermove, pointerup, pointercancel, keydown, contextmenu, touchmove } = listeners;
    if (on) {
      window.addEventListener("pointermove", pointermove);
      window.addEventListener("pointerup", pointerup);
      window.addEventListener("pointercancel", pointercancel);
      window.addEventListener("keydown", keydown, true);
      window.addEventListener("contextmenu", contextmenu);
      document.addEventListener("touchmove", touchmove, { passive: false });
    } else {
      window.removeEventListener("pointermove", pointermove);
      window.removeEventListener("pointerup", pointerup);
      window.removeEventListener("pointercancel", pointercancel);
      window.removeEventListener("keydown", keydown, true);
      window.removeEventListener("contextmenu", contextmenu);
      document.removeEventListener("touchmove", touchmove);
    }
  }

  function arm(e: ReactPointerEvent<HTMLElement>, g: Pick<Gesture, "kind" | "key" | "rest" | "corner">) {
    if (gesture.current || e.button !== 0) return;
    const hold = g.rest ? 400 : g.kind === "resize" ? 0 : e.pointerType === "touch" ? 180 : 0;
    gesture.current = { ...g, pointerId: e.pointerId, el: e.currentTarget, hold, started: false, sx: e.clientX, sy: e.clientY, x: e.clientX, y: e.clientY, gx: 0, gy: 0, w: 0, h: 0, lx: 0, ly: 0, from: live.current.order, target: null, k: null };
    listen(true);
    if (g.kind === "resize") { e.preventDefault(); begin(); }
    else if (hold) gesture.current.timer = window.setTimeout(begin, hold);
  }
  function onMove(e: PointerEvent) {
    const g = gesture.current;
    if (!g || e.pointerId !== g.pointerId) return;
    g.x = e.clientX; g.y = e.clientY;
    if (!g.started) {
      const d = Math.hypot(g.x - g.sx, g.y - g.sy);
      if (g.hold && d > 8) disarm(); // it was a scroll, or a slip before the hold finished
      else if (!g.hold && d > 4) begin();
      return;
    }
    update();
  }
  function onUp(e: PointerEvent) { if (gesture.current && e.pointerId === gesture.current.pointerId) end(gesture.current.started); }
  function onCancel(e: PointerEvent) { if (gesture.current && e.pointerId === gesture.current.pointerId) end(false); }
  function onEscape(e: KeyboardEvent) {
    const g = gesture.current;
    if (!g || g.kind === "key" || e.key !== "Escape") return;
    e.preventDefault(); e.stopPropagation();
    end(false);
  }
  function disarm() {
    const g = gesture.current;
    if (g?.timer) clearTimeout(g.timer);
    gesture.current = null;
    listen(false);
  }

  function begin() {
    const g = gesture.current;
    if (!g || g.started) return;
    g.started = true;
    if (g.timer) clearTimeout(g.timer);
    const r = g.el!.getBoundingClientRect();
    if (g.kind === "new") { g.w = Math.min(r.width, 288); g.h = 88; g.gx = g.w / 2; g.gy = g.h / 2; }
    else { g.w = r.width; g.h = r.height; g.gx = g.sx - r.left; g.gy = g.sy - r.top; }
    if (g.rest) onLiftAtRest();
    const s = live.current.scale;
    const gr = grid.current!.getBoundingClientRect();
    g.lx = (r.left - gr.left) / s; g.ly = (r.top - gr.top) / s;
    if (g.pointerId !== undefined && g.el?.hasPointerCapture?.(g.pointerId) === false) { try { g.el.setPointerCapture(g.pointerId); } catch { /* the element is gone */ } }
    window.getSelection()?.removeAllRanges();
    if (g.kind !== "resize") navigator.vibrate?.(8);
    setLifted(g.kind === "new"
      ? { key: g.key, kind: g.kind, left: g.sx - g.gx, top: g.sy - g.gy, w: g.w, h: g.h }
      : { key: g.key, kind: g.kind, left: g.lx, top: g.ly, w: g.w / s, h: g.h / s, origin: `${g.gx / s}px ${g.gy / s}px` });
    if (g.kind === "move") { g.k = g.from.findIndex((i) => i.key === g.key); g.target = g.from; setPreview(g.from); announce(`Picked up ${position(g.from, g.key)}.`); }
    if (g.kind === "resize") { g.target = g.from; setPreview(g.from); }
    requestAnimationFrame(scrollLoop);
  }
  function update() {
    const g = gesture.current;
    if (!g?.started) return;
    if (g.kind === "move" || g.kind === "new") {
      if (g.kind === "new" && ghostRef.current) ghostRef.current.style.transform = `translate(${g.x - g.sx}px, ${g.y - g.sy}px) scale(1.02)`;
      if (g.kind === "move" && g.el) {
        // The card lives in the scaled grid: convert the pointer to grid space so it stays under the finger 1:1, scrolled or not.
        const s = live.current.scale;
        const gr = grid.current!.getBoundingClientRect();
        g.el.style.transform = `translate(${(g.x - g.gx - gr.left) / s - g.lx}px, ${(g.y - g.gy - gr.top) / s - g.ly}px) scale(1.02)`;
      }
      const base = g.from.filter((i) => i.key !== g.key);
      const item = g.from.find((i) => i.key === g.key) ?? { key: g.key, size: sizeOf(g.key) };
      if (g.kind === "new") {
        const r = grid.current!.getBoundingClientRect();
        const lib = root.current?.querySelector("[data-library]")?.getBoundingClientRect();
        const overLib = lib && g.x >= lib.left && g.x <= lib.right && g.y >= lib.top && g.y <= lib.bottom;
        const over = !overLib && g.x >= r.left - 24 && g.x <= r.right + 24 && g.y >= r.top - 48 && g.y <= r.bottom + 160;
        if (!over) {
          if (g.k !== null) { g.k = null; g.target = null; capture(); setPreview(null); }
          return;
        }
      }
      // Halfway between the pointer and the card's centre: a big card grabbed by a corner still goes where the hand is.
      const k = bestIndex(base, item, (g.x - g.gx + g.w / 2 + g.x) / 2, (g.y - g.gy + g.h / 2 + g.y) / 2, g.k, geometry());
      if (k === g.k) return;
      g.k = k;
      g.target = insert(base, k, item);
      show(g.target);
      if (g.kind === "move") announce(position(g.target, g.key));
    } else if (g.kind === "resize") {
      const current = g.target!.find((i) => i.key === g.key)!.size;
      const best = bestSize(g.from, g.key, sizes(g.key), current, g.w + g.x - g.sx, g.corner ? g.h + g.y - g.sy : null, geometry());
      if (best === current) return;
      g.target = g.from.map((i) => (i.key === g.key ? { ...i, size: best } : i));
      show(g.target);
      announce(`${title(g.key)}, ${SIZE_NAME[best].toLowerCase()}`);
    }
  }
  function scrollLoop() {
    const g = gesture.current;
    if (!g?.started || g.kind === "key") return;
    const main = root.current?.closest("main");
    if (main && g.kind !== "resize") {
      const m = main.getBoundingClientRect();
      const lib = root.current?.querySelector("[data-library]")?.getBoundingClientRect();
      const bottom = lib && lib.top > m.top + 100 && lib.left <= m.left + 1 ? Math.min(m.bottom, lib.top) : m.bottom; // phone sheet
      const v = g.y < m.top + EDGE ? -(m.top + EDGE - g.y) : g.y > bottom - EDGE ? g.y - (bottom - EDGE) : 0;
      if (v) {
        const was = main.scrollTop;
        main.scrollTop += Math.max(-20, Math.min(20, v / 3));
        if (main.scrollTop !== was) update();
      }
    }
    requestAnimationFrame(scrollLoop);
  }
  /** Ends the running gesture; `commit` false puts everything back. */
  function end(commit: boolean) {
    const g = gesture.current;
    if (!g) return;
    if (!g.started) { disarm(); return; }
    capture(g.kind === "resize" ? undefined : g.key);
    if (g.el && g.kind === "move") g.el.style.transform = "";
    const next = commit ? g.target : null;
    if (g.kind === "new") {
      if (next) onAdd(next, g.key, g.from);
    } else if (next && !sameOrder(next, g.from)) {
      onChange(next);
      announce(g.kind === "resize" ? `${title(g.key)} is now ${SIZE_NAME[next.find((i) => i.key === g.key)!.size].toLowerCase()}.` : `Dropped. ${position(next, g.key)}.`);
    } else {
      announce(commit ? `Dropped. ${position(g.from, g.key)}.` : `Move cancelled. ${position(g.from, g.key)}.`);
    }
    if (g.kind === "key") focus(`[data-flip="${g.key}"]`);
    setPreview(null);
    setLifted(null);
    disarm();
  }
  useLayoutEffect(() => {
    live.current = page;
    latest.current = { onMove, onUp, onCancel, onEscape };
  });
  useEffect(() => () => { if (gesture.current) disarm(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // Keyboard: Space or Enter picks up, arrows move, Space or Enter drops, Escape puts it back.
  function pickUp(key: WidgetKey) {
    const order = live.current.order;
    gesture.current = { kind: "key", key, hold: 0, started: true, sx: 0, sy: 0, x: 0, y: 0, gx: 0, gy: 0, w: 0, h: 0, lx: 0, ly: 0, from: order, target: order, k: order.findIndex((i) => i.key === key) };
    setLifted({ key, kind: "key", left: 0, top: 0, w: 0, h: 0 });
    setPreview(order);
    announce(`Picked up ${position(order, key)}. Arrow keys move it, Space drops it, Escape puts it back.`);
  }
  function onCardKey(e: ReactKeyboardEvent<HTMLElement>, key: WidgetKey) {
    if (e.target !== e.currentTarget) return;
    const g = gesture.current;
    if (!g) {
      if (e.key === " " || e.key === "Enter") { e.preventDefault(); pickUp(key); }
      return;
    }
    if (g.kind !== "key" || g.key !== key) return;
    if (e.key === " " || e.key === "Enter") { e.preventDefault(); end(true); return; }
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); end(false); return; }
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    const base = g.from.filter((i) => i.key !== key);
    const item = g.from.find((i) => i.key === key)!;
    const k = arrowIndex(base, item, g.k!, e.key, geometry());
    if (k === g.k) { announce(`${position(g.target!, key)}. ${k === 0 ? "Already first." : "Already last."}`); return; }
    g.k = k;
    g.target = insert(base, k, item);
    show(g.target);
    announce(position(g.target, key));
    requestAnimationFrame(() => root.current?.querySelector(`[data-flip="${key}"]`)?.scrollIntoView({ block: "nearest", behavior: reduced() ? "auto" : "smooth" }));
  }
  /** Focus leaving a card held by the keyboard drops it there. */
  function onCardBlur(e: FocusEvent<HTMLElement>, key: WidgetKey) {
    const g = gesture.current;
    if (g?.kind === "key" && g.key === key && e.target === e.currentTarget && !e.currentTarget.contains(e.relatedTarget as Node)) end(true);
  }

  return {
    preview, lifted, ghostRef, arm, pickUp, onCardKey, onCardBlur, position,
    /** Drops whatever is held where it is. */
    finish: () => { if (gesture.current) end(true); },
    busy: () => gesture.current !== null,
  };
}
