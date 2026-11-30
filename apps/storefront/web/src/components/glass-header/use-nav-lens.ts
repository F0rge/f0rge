"use client";

import { useEffect, useRef, type RefObject } from "react";

/**
 * Desktop links: a small glass capsule (.glass-lens) sits behind the current link and slides to the hovered or
 * focused one, then settles back. The leading edge moves faster than the trailing one, so it stretches, then settles.
 */
export function useNavLens(navRef: RefObject<HTMLElement | null>, pathname: string) {
  const settle = useRef<(instant?: boolean) => void>(() => {});

  useEffect(() => {
    const nav = navRef.current;
    const lens = nav?.querySelector<HTMLElement>(".glass-lens");
    if (!nav || !lens) return;
    let lastLeft: number | null = null;
    const move = (link: HTMLAnchorElement | null, instant = false) => {
      nav.querySelectorAll("a").forEach((a) => a.toggleAttribute("data-lensed", a === link));
      if (!link) { lens.removeAttribute("data-on"); return; }
      const box = nav.getBoundingClientRect(), r = link.getBoundingClientRect();
      const left = r.left - box.left, right = box.right - r.right;
      const jump = instant || !lens.hasAttribute("data-on") || lastLeft === null;
      lens.style.transitionDuration = jump ? "0s, 0s, .2s" : left > lastLeft! ? ".36s, .24s, .2s" : ".24s, .36s, .2s"; // left, right, opacity
      lens.style.left = `${left}px`;
      lens.style.right = `${right}px`;
      lens.setAttribute("data-on", "");
      lastLeft = left;
    };
    const current = () => nav.querySelector<HTMLAnchorElement>('a[aria-current="page"]');
    settle.current = (instant) => move(current(), instant);
    const over = (event: Event) => {
      const link = (event.target as Element).closest("a");
      if (link) move(link);
    };
    const leave = () => settle.current();
    const blur = (event: FocusEvent) => { if (!nav.contains(event.relatedTarget as Node | null)) settle.current(); };
    nav.addEventListener("pointerover", over);
    nav.addEventListener("pointerleave", leave);
    nav.addEventListener("focusin", over);
    nav.addEventListener("focusout", blur);
    const resized = new ResizeObserver(() => settle.current(true));
    resized.observe(nav);
    return () => {
      nav.removeEventListener("pointerover", over);
      nav.removeEventListener("pointerleave", leave);
      nav.removeEventListener("focusin", over);
      nav.removeEventListener("focusout", blur);
      resized.disconnect();
    };
  }, [navRef]);

  useEffect(() => { settle.current(); }, [pathname]);
}
