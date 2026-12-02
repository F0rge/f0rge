"use client";

import { useEffect, useRef } from "react";
import { createReedWake } from "./reed-wake-paint";
import styles from "./reed-wake.module.css";

const revealDuration = 420;
const fadeDuration = 1600;
const pointerStillDelay = 700;
const tapDwell = 2400;
const tapTolerance = 10;

function smooth(fraction: number) {
  const t = Math.max(0, Math.min(1, fraction));
  return t * t * (3 - 2 * t);
}

function clear(context: CanvasRenderingContext2D) {
  context.resetTransform();
  context.clearRect(0, 0, context.canvas.width, context.canvas.height);
}

function attachWake(logo: HTMLElement, panel: HTMLElement, card: HTMLElement, drawing: CanvasRenderingContext2D) {
  const visible = drawing.canvas;
  const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let width = 0;
  let height = 0;
  let field: ReturnType<typeof createReedWake> | undefined;
  let born = 0;
  let snapshot: HTMLCanvasElement | undefined;
  let blend: CanvasRenderingContext2D | null = null;
  let frame: number | undefined;
  let ramp = { from: 0, to: 0, start: 0, duration: 1 };
  let inside = false;
  let moving = false;
  let lastPointer: { x: number; y: number } | undefined;
  let touch: { id: number; x: number; y: number } | undefined;
  let stillTimer: number | undefined;
  let dwellTimer: number | undefined;

  function size() {
    const box = logo.getBoundingClientRect();
    width = box.width;
    height = box.height;
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(width * ratio));
    const h = Math.max(1, Math.round(height * ratio));
    if (visible.width !== w || visible.height !== h) {
      visible.width = w;
      visible.height = h;
      snapshot = undefined;
    }
  }

  function strength(now: number) {
    return ramp.from + (ramp.to - ramp.from) * smooth((now - ramp.start) / ramp.duration);
  }

  function rest() {
    if (frame !== undefined) cancelAnimationFrame(frame);
    frame = undefined;
    field = undefined;
    snapshot = undefined;
    blend = null;
    ramp = { from: 0, to: 0, start: 0, duration: 1 };
    clear(drawing);
    visible.style.opacity = "0";
    logo.dataset.active = "false";
    logo.removeAttribute("data-releasing");
  }

  function paint(target: CanvasRenderingContext2D, time: number) {
    clear(target);
    target.save();
    target.setTransform(visible.width / width, 0, 0, visible.height / height, 0, 0);
    field?.(target, width, height, Math.max(0, time - born) / 1000);
    target.restore();
  }

  function draw(time: number) {
    frame = undefined;
    if (!field || !width || !height || (ramp.to === 0 && time >= ramp.start + ramp.duration)) {
      rest();
      return;
    }
    const mix = smooth((time - born) / revealDuration);
    if (snapshot && blend && mix < 1) {
      paint(blend, time);
      clear(drawing);
      drawing.save();
      drawing.globalAlpha = 1 - mix;
      drawing.drawImage(snapshot, 0, 0);
      drawing.globalCompositeOperation = "lighter";
      drawing.globalAlpha = mix;
      drawing.drawImage(blend.canvas, 0, 0);
      drawing.restore();
    } else {
      snapshot = undefined;
      paint(drawing, time);
    }
    visible.style.opacity = String(strength(time));
    frame = requestAnimationFrame(draw);
  }

  function light(x: number, y: number, fresh: boolean) {
    if (motion.matches || document.hidden) return;
    const now = performance.now();
    if (fresh || !field) {
      size();
      if (!width || !height) return;
      if (field && strength(now) > .001) {
        // A retap may interrupt a blend. Crossfade from the last displayed frame.
        snapshot ??= document.createElement("canvas");
        snapshot.width = visible.width;
        snapshot.height = visible.height;
        snapshot.getContext("2d")?.drawImage(visible, 0, 0);
        blend ??= document.createElement("canvas").getContext("2d");
        if (blend) {
          blend.canvas.width = visible.width;
          blend.canvas.height = visible.height;
        }
      }
      field = createReedWake(Math.max(0, Math.min(1, x)), Math.max(0, Math.min(1, y)));
      born = now;
    }
    if (ramp.to !== 1) ramp = { from: strength(now), to: 1, start: now, duration: revealDuration };
    logo.dataset.active = "true";
    logo.removeAttribute("data-releasing");
    if (frame === undefined) frame = requestAnimationFrame(draw);
  }

  function release() {
    if (!field || moving || dwellTimer !== undefined || ramp.to === 0) return;
    const now = performance.now();
    ramp = { from: strength(now), to: 0, start: now, duration: fadeDuration };
    logo.setAttribute("data-releasing", "");
  }

  function dwell() {
    window.clearTimeout(dwellTimer);
    dwellTimer = window.setTimeout(() => {
      dwellTimer = undefined;
      release();
    }, tapDwell);
  }

  function atPointer(event: PointerEvent, fresh: boolean) {
    const box = logo.getBoundingClientRect();
    if (box.width && box.height) light((event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height, fresh);
  }

  function hover(event: PointerEvent) {
    if (motion.matches) return;
    if (event.pointerType === "touch") {
      if (touch?.id === event.pointerId && Math.hypot(event.clientX - touch.x, event.clientY - touch.y) > tapTolerance) touch = undefined;
      return;
    }
    if (event.type === "pointermove" && lastPointer?.x === event.clientX && lastPointer.y === event.clientY) return;
    lastPointer = { x: event.clientX, y: event.clientY };
    atPointer(event, !inside);
    inside = true;
    moving = true;
    window.clearTimeout(stillTimer);
    stillTimer = window.setTimeout(() => { moving = false; release(); }, pointerStillDelay);
  }

  function leave(event: PointerEvent) {
    if (event.pointerType === "touch") return;
    inside = false;
    moving = false;
    lastPointer = undefined;
    window.clearTimeout(stillTimer);
    release();
  }

  function touchDown(event: PointerEvent) {
    if (event.pointerType === "touch" && event.isPrimary && !motion.matches) {
      touch = { id: event.pointerId, x: event.clientX, y: event.clientY };
    }
  }

  function touchUp(event: PointerEvent) {
    if (!touch || event.pointerId !== touch.id) return;
    const distance = Math.hypot(event.clientX - touch.x, event.clientY - touch.y);
    touch = undefined;
    if (distance > tapTolerance || motion.matches) return;
    atPointer(event, true);
    dwell();
  }

  function focusIn(event: FocusEvent) {
    if (!(event.target instanceof HTMLAnchorElement) || !event.target.matches(":focus-visible") || motion.matches) return;
    const index = Array.from(card.querySelectorAll<HTMLAnchorElement>("a[href]")).indexOf(event.target);
    light(.14 + index * .23, .24 + index * .15, true);
    dwell();
  }

  function focusOut() {
    window.clearTimeout(dwellTimer);
    dwellTimer = undefined;
    release();
  }

  function stop() {
    window.clearTimeout(stillTimer);
    window.clearTimeout(dwellTimer);
    dwellTimer = undefined;
    inside = false;
    moving = false;
    lastPointer = undefined;
    touch = undefined;
    rest();
  }

  const events = new AbortController();
  const options = { passive: true, signal: events.signal };
  panel.addEventListener("pointerenter", hover, options);
  panel.addEventListener("pointermove", hover, options);
  panel.addEventListener("pointerleave", leave, options);
  panel.addEventListener("pointerdown", touchDown, options);
  panel.addEventListener("pointerup", touchUp, options);
  panel.addEventListener("pointercancel", () => { touch = undefined; }, options);
  card.addEventListener("focusin", focusIn, options);
  card.addEventListener("focusout", focusOut, options);
  motion.addEventListener("change", stop, options);
  document.addEventListener("visibilitychange", () => { if (document.hidden) stop(); }, options);
  const resize = new ResizeObserver(() => { if (field) size(); });
  resize.observe(logo);
  return () => { events.abort(); resize.disconnect(); stop(); };
}

export function ReedWake({ className = "" }: { className?: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const mark = canvas.current?.parentElement;
    const pane = mark?.parentElement;
    const card = pane?.closest<HTMLElement>("[data-glass-dark]");
    const context = canvas.current?.getContext("2d");
    if (mark && pane && card && context) return attachWake(mark, pane, card, context);
  }, []);

  return <span aria-hidden="true" data-reed-wake="" data-active="false" className={`${styles.mark} ${className}`}>
    <canvas className={styles.light} ref={canvas} />
  </span>;
}
