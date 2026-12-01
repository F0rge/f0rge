"use client";

import { useCallback, useRef, type ReactNode } from "react";
import { Dialog, DialogContent } from "@f0rge/ui";

/** Starts the panel exactly on the header's glass shape (bar or pill) so its top row mirrors the header's row. */
function placeOnHeader(popup: HTMLElement) {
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
  for (const [name, value] of Object.entries(vars)) popup.style.setProperty(name, `${value}px`);
  popup.style.setProperty("--m-r", getComputedStyle(shapeEl).borderTopLeftRadius);
}

type GlassPanelProps = {
  open: boolean;
  onOpenChange(open: boolean): void;
  /** Skip the shrink when the menu hands over to the bag: only one panel shows at a time. */
  handOver?: boolean;
  /** Focused on close when the element that opened the panel is gone, disabled (Add to bag at the stock cap) or never took focus (Safari does not focus buttons on click). */
  returnFocus: string;
  className: string;
  children: ReactNode;
  "aria-label"?: string;
};

/**
 * The kit Dialog as a glass panel that grows out of the header and shrinks back into it (glass.css). Base UI owns
 * the modal behaviour: focus trap, Escape, outside press, scroll lock and focus return.
 */
export function GlassPanel({ open, onOpenChange, handOver, returnFocus, className, children, ...aria }: GlassPanelProps) {
  const opener = useRef<Element | null>(null);
  // Runs as the popup mounts, before Base UI moves focus into it.
  const place = useCallback((popup: HTMLDivElement | null) => {
    if (!popup) return;
    opener.current = document.activeElement;
    placeOnHeader(popup);
  }, []);
  const finalFocus = useCallback(() => {
    const from = opener.current;
    return from instanceof HTMLElement && from !== document.body && from.isConnected && from.getClientRects().length > 0 && !from.matches(":disabled")
      ? true
      : document.querySelector<HTMLElement>(returnFocus);
  }, [returnFocus]);

  return <Dialog open={open} onOpenChange={(next) => onOpenChange(next)}>
    <DialogContent ref={place} showCloseButton={false} className={className} finalFocus={finalFocus} data-hand-over={handOver ? "" : undefined} {...aria}>
      {children}
    </DialogContent>
  </Dialog>;
}
