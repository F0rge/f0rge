"use client";

import { useEffect, useEffectEvent, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";

const FOCUSABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';
const CLOSE_MS = 260; // glass-shrink in glass.css
const unlockIfIdle = () => {
  if (!document.querySelector("dialog.glass-panel[open]")) document.documentElement.removeAttribute("data-glass-lock");
};

/** Starts the panel exactly on the header's glass shape (bar or pill) so its top row mirrors the header's row. */
function placeOnHeader(dialog: HTMLDialogElement) {
  const header = document.querySelector<HTMLElement>("[data-glass-header]");
  const shapeEl = header?.querySelector<HTMLElement>("[data-glass-shape]");
  const bag = header?.querySelector<HTMLElement>("[data-glass-bag]");
  if (!header || !shapeEl || !bag) return;
  const shape = shapeEl.getBoundingClientRect();
  const logo = header.querySelector("[data-storefront-brand-link] img");
  const lead = innerWidth >= 1024 && logo?.getClientRects().length
    ? logo.getBoundingClientRect().left - 10
    : ([...header.querySelectorAll(".glass-slide-l")].find((el) => el.getClientRects().length)?.getBoundingClientRect().left ?? shape.left);
  const vars = {
    "--m-top": shape.top, "--m-left": shape.left, "--m-right": document.documentElement.clientWidth - shape.right,
    "--m-h": shape.height, "--m-pl": lead - shape.left, "--m-pr": shape.right - bag.getBoundingClientRect().right,
  };
  for (const [name, value] of Object.entries(vars)) dialog.style.setProperty(name, `${value}px`);
  dialog.style.setProperty("--m-r", getComputedStyle(shapeEl).borderTopLeftRadius);
}

type GlassPanelProps = {
  open: boolean;
  onClose(): void;
  /** Skip the shrink, e.g. when the menu hands over to the bag: only one panel shows at a time. */
  instantClose?: boolean;
  /** Focused if the browser has nowhere to return focus (Safari does not focus buttons on click). */
  returnFocus: string;
  onOpened?(): void;
  className: string;
  children: ReactNode;
  "aria-label"?: string;
  "aria-labelledby"?: string;
  "aria-describedby"?: string;
};

/**
 * A glass panel that grows out of the header and shrinks back into it. A native modal <dialog> gives the top layer,
 * inert page, Escape and focus return; this adds the morph, the page scroll lock, outside-tap close and a Tab wrap.
 */
export function GlassPanel({ open, onClose, instantClose, returnFocus, onOpened, className, children, ...aria }: GlassPanelProps) {
  const ref = useRef<HTMLDialogElement>(null);
  // Content is mounted only while open or shrinking, as with the drawer before: no hidden duplicate of the bag in the page.
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);
  const opened = useEffectEvent(() => onOpened?.());
  // Focus is still on the hidden close button when the browser had nothing to return it to (focus fixup comes later).
  const fallbackFocus = useEffectEvent(() => {
    const active = document.activeElement;
    if (!active || active === document.body || ref.current?.contains(active)) document.querySelector<HTMLElement>(returnFocus)?.focus();
  });

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open) {
      dialog.removeAttribute("data-closing");
      if (dialog.open) return;
      placeOnHeader(dialog);
      dialog.showModal();
      document.documentElement.setAttribute("data-glass-lock", "");
      dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus({ preventScroll: true });
      opened();
      return;
    }
    if (!dialog.open) return;
    const finish = () => {
      dialog.removeAttribute("data-closing");
      dialog.close();
      unlockIfIdle();
      fallbackFocus();
      setMounted(false);
    };
    if (instantClose || matchMedia("(prefers-reduced-motion: reduce)").matches) { finish(); return; }
    dialog.setAttribute("data-closing", "");
    const timer = window.setTimeout(finish, CLOSE_MS);
    return () => clearTimeout(timer);
  }, [open, instantClose]);

  // Unmounting while open (should not happen: the header and bag live in the root layout) must not leave the page locked.
  useEffect(() => unlockIfIdle, []);

  const outside = (event: MouseEvent<HTMLDialogElement>) => {
    if (event.target !== event.currentTarget) return;
    const box = event.currentTarget.getBoundingClientRect();
    if (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom) onClose();
  };
  const wrapTab = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Tab") return;
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.getClientRects().length);
    const [first, last] = [items[0], items.at(-1)];
    if (!first || !last) return;
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
  };

  return <dialog ref={ref} className={className} {...aria}
    onCancel={(event) => { event.preventDefault(); onClose(); }}
    onClose={() => { unlockIfIdle(); if (open) onClose(); }}
    onClick={outside} onKeyDown={wrapTab}>
    {(open || mounted) && children}
  </dialog>;
}
