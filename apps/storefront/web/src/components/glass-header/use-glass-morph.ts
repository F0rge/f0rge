"use client";

import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { GLIDE_MS, GLIDE_THRESHOLD, easeOutCubic, morphProgress, shapeSize, supportsRefraction, type PillGeometry } from "@/lib/glass-morph";
import { createRefraction } from "./refraction";

const visible = (el: Element): el is HTMLElement => el.getClientRects().length > 0;
const px = (style: CSSStyleDeclaration, name: string) => parseFloat(style.getPropertyValue(name)) || 0;

/**
 * Drives the header's bar-to-pill morph: one passive, rAF-throttled scroll listener sets --p (0..1), the adaptive
 * tint (data-under) and, in Chromium, the refraction map. Layout is read only when sizes change (ResizeObserver).
 * The row keeps the top-of-page layout the server rendered; measure() works out, from that layout, where each group
 * sits in the pill and sets --dl/--dr (the travel), --pill-w and --glass-vw. Nothing changes layout, so no shift.
 */
export function useGlassMorph(headerRef: RefObject<HTMLElement | null>, stripRef: RefObject<HTMLElement | null>, pathname: string) {
  const retint = useRef(() => {});

  useLayoutEffect(() => {
    const header = headerRef.current, strip = stripRef.current;
    if (!header || !strip) return;
    const row = header.querySelector<HTMLElement>(".glass-row")!;
    const end = row.querySelector<HTMLElement>(".glass-end")!;
    const main = document.getElementById("main-content");
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    const map = header.querySelector<SVGFEImageElement>("[data-glass-map]");
    const urlBackdrop = CSS.supports("backdrop-filter", "url(#a)") || CSS.supports("-webkit-backdrop-filter", "url(#a)");
    const refraction = map && supportsRefraction(navigator.userAgent, urlBackdrop) ? createRefraction(map) : null;
    header.dataset.glass = refraction ? "refract" : "frost";

    let stickAt = 0, shown = -1, tweening = false, frame = 0, tintFrame = 0;
    let geometry: PillGeometry = { viewport: innerWidth, pillWidth: innerWidth, barHeight: 60, pillHeight: 52 };

    function measure() {
      // Box edges minus the slide transform in force: the top-of-page layout, at any --p, to the sub-pixel.
      const at = (el: HTMLElement) => {
        const r = el.getBoundingClientRect(), shift = new DOMMatrixReadOnly(getComputedStyle(el).transform).m41;
        return { left: r.left - shift, right: r.right - shift };
      };
      const style = getComputedStyle(header!);
      const viewport = document.documentElement.clientWidth; // without a classic scrollbar, unlike 100vw
      const box = header!.getBoundingClientRect();
      const padL = px(style, "--pad-l"), padR = px(style, "--pad-r"), endGap = px(style, "--end-gap");
      // The widest the pill (and the bar's row) can be: the viewport minus its side gutters.
      const available = box.width - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const read = () => {
        const lefts = [...row.querySelectorAll(".glass-slide-l")].filter(visible); // the logo is hidden on the 404 page
        const first = lefts[0] ?? end, last = lefts.at(-1) ?? end;
        const start = at(first).left - parseFloat(getComputedStyle(first).marginLeft);
        const { left: endStart, right: endEnd } = at(end);
        // Desktop pill: insets + logo and links + row gap + endGap + the end group (Account, sign-in buttons, bag).
        return { start, endEnd, needed: padL + (at(last).right - start) + 4 + endGap + (endEnd - endStart) + padR };
      };
      // Decide with the sign-in buttons showing. If even the widest pill cannot hold them (desktop only, where they
      // show), drop them for this width: the Account link leads to sign-in. Same in the bar, so scrolling never reflows.
      header!.removeAttribute("data-compact");
      let { start, endEnd, needed } = read();
      if (endGap && needed > available && row.querySelector(".glass-auth .header-auth")) {
        header!.setAttribute("data-compact", "");
        ({ start, endEnd, needed } = read());
      }
      // Phone and tablet: a fixed pill up to 600px. Desktop: the pill hugs its content.
      const pillWidth = Math.min(available, endGap ? needed : 600);
      const pillLeft = box.left + (box.width - pillWidth) / 2;
      header!.style.setProperty("--glass-vw", `${viewport}px`);
      header!.style.setProperty("--pill-w", `${pillWidth}px`);
      header!.style.setProperty("--dl", `${pillLeft + padL - start}px`);
      header!.style.setProperty("--dr", `${pillLeft + pillWidth - padR - endEnd}px`);
      stickAt = strip!.offsetHeight;
      geometry = { viewport, pillWidth, barHeight: px(style, "--bar-h"), pillHeight: px(style, "--pill-h") };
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
    // Content can change under a resting header without a scroll (client navigation, filters): re-check the tint.
    retint.current = () => { cancelAnimationFrame(tintFrame); tintFrame = requestAnimationFrame(tint); };

    measure();
    apply(target(), true);
    // Re-measure whenever the viewport or either group changes size: Clerk renders Sign in / Sign up after hydration,
    // and the row's own box never changes (it keeps the bar layout), so watching it alone misses them. ResizeObserver
    // already delivers once per frame, after layout and before paint, so this is coalesced and never paints stale.
    const resized = new ResizeObserver(() => { measure(); apply(shown < 0 ? target() : shown, true); });
    for (const el of [header, row, end, ...row.querySelectorAll(".glass-slide-l")]) resized.observe(el);
    const contentChanged = new ResizeObserver(() => retint.current());
    if (main) contentChanged.observe(main);
    addEventListener("scroll", schedule, { passive: true });
    reduced.addEventListener("change", schedule);
    return () => {
      resized.disconnect();
      contentChanged.disconnect();
      removeEventListener("scroll", schedule);
      reduced.removeEventListener("change", schedule);
      cancelAnimationFrame(frame);
      cancelAnimationFrame(tintFrame);
      refraction?.dispose();
    };
  }, [headerRef, stripRef]);

  useEffect(() => { retint.current(); }, [pathname]);
}
