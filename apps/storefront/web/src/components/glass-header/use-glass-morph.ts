"use client";

import { useLayoutEffect, type RefObject } from "react";
import { GLIDE_MS, GLIDE_THRESHOLD, easeOutCubic, morphProgress, shapeSize, supportsRefraction, type PillGeometry } from "@/lib/glass-morph";
import { createRefraction } from "./refraction";

const visible = (el: Element) => el.getClientRects().length > 0;

/**
 * Drives the header's bar-to-pill morph: one passive, rAF-throttled scroll listener sets --p (0..1), the adaptive
 * tint (data-under) and, in Chromium, the refraction map. Layout is measured only on resize (ResizeObserver).
 * The server renders the top-of-page bar directly; this lays the row out as the pill ([data-morph]) and sets
 * --dl/--dr so that at --p 0 the groups still sit exactly where the server put them.
 */
export function useGlassMorph(headerRef: RefObject<HTMLElement | null>, stripRef: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const header = headerRef.current, strip = stripRef.current;
    if (!header || !strip) return;
    const pill = header.querySelector<HTMLElement>(".glass-pill")!;
    const row = header.querySelector<HTMLElement>(".glass-row")!;
    const bag = header.querySelector<HTMLElement>("[data-glass-bag]")!;
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    const map = header.querySelector<SVGFEImageElement>("[data-glass-map]");
    const urlBackdrop = CSS.supports("backdrop-filter", "url(#a)") || CSS.supports("-webkit-backdrop-filter", "url(#a)");
    const refraction = map && supportsRefraction(navigator.userAgent, urlBackdrop) ? createRefraction(map) : null;
    header.dataset.glass = refraction ? "refract" : "frost";

    let stickAt = 0, shown = -1, tweening = false, frame = 0;
    let geometry: PillGeometry = { viewport: innerWidth, pillWidth: innerWidth, barHeight: 60, pillHeight: 52 };

    function measure() {
      // Any left-group item will do (the logo is hidden on the 404 page); they all slide together.
      const lead = [...row.querySelectorAll(".glass-slide-l")].find(visible) ?? row;
      header!.style.setProperty("--dl", "0px");
      header!.style.setProperty("--dr", "0px");
      header!.removeAttribute("data-morph");
      const top = { left: lead.getBoundingClientRect().left, right: bag.getBoundingClientRect().right };
      header!.setAttribute("data-morph", "");
      header!.style.setProperty("--dl", `${top.left - lead.getBoundingClientRect().left}px`);
      header!.style.setProperty("--dr", `${top.right - bag.getBoundingClientRect().right}px`);
      const style = getComputedStyle(header!);
      stickAt = strip!.offsetHeight;
      geometry = { viewport: innerWidth, pillWidth: pill.offsetWidth, barHeight: parseFloat(style.getPropertyValue("--bar-h")), pillHeight: parseFloat(style.getPropertyValue("--pill-h")) };
    }

    function tint() {
      // Lighter, slightly more opaque glass over a dark section. One hit test, read before any write.
      const box = header!.getBoundingClientRect();
      const under = document.elementsFromPoint(innerWidth / 2, box.top + box.height / 2).find((el) => !header!.contains(el));
      header!.dataset.under = under?.closest("[data-glass-dark]") ? "dark" : "light";
    }

    function apply(p: number, final = false) {
      tint();
      shown = p;
      header!.style.setProperty("--p", p.toFixed(4));
      refraction?.sync(shapeSize(p, geometry), final);
    }

    const target = () => morphProgress(scrollY, stickAt, reduced.matches);
    function update() {
      frame = 0;
      if (tweening) return;
      const next = target();
      if (!reduced.matches && shown >= 0 && Math.abs(next - shown) > GLIDE_THRESHOLD) {
        // A jump (hash link, Home/End key, fast fling): glide there instead of snapping.
        tweening = true;
        const from = shown, start = performance.now();
        const step = (now: number) => {
          const k = Math.min(1, (now - start) / GLIDE_MS);
          apply(from + (target() - from) * easeOutCubic(k));
          if (k < 1) frame = requestAnimationFrame(step);
          else { tweening = false; update(); }
        };
        frame = requestAnimationFrame(step);
        return;
      }
      if (next !== shown) apply(next);
      else tint();
    }
    const schedule = () => { if (!frame) frame = requestAnimationFrame(update); };

    measure();
    apply(target(), true);
    const resized = new ResizeObserver(() => { measure(); apply(shown < 0 ? target() : shown, true); });
    resized.observe(header);
    resized.observe(row);
    addEventListener("scroll", schedule, { passive: true });
    reduced.addEventListener("change", schedule);
    return () => {
      resized.disconnect();
      removeEventListener("scroll", schedule);
      reduced.removeEventListener("change", schedule);
      cancelAnimationFrame(frame);
      refraction?.dispose();
    };
  }, [headerRef, stripRef]);
}
