"use client";
// The side panel behind a card's Open: the numbers behind the chart, settings and a link to the full page.
import { IconButton } from "@carbon/react";
import { Close } from "@carbon/icons-react";
import { useEffect, useRef, type MouseEvent, type ReactNode } from "react";
import type { WidgetDef } from "../contract";
import styles from "./shell.module.css";

/** Escape, the close button and the backdrop close it. A product link closes it first, so the SKU panel docks on the page. */
export function DetailPanel({ def, periodLabel, onClose }: { def: WidgetDef | null; periodLabel: ReactNode; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { if (def && dialog.current && !dialog.current.open) dialog.current.showModal(); }, [def]);
  function close() {
    dialog.current?.close();
    onClose();
  }
  function onClickCapture(e: MouseEvent<HTMLDialogElement>) {
    const link = (e.target as HTMLElement).closest("[data-sku-link]");
    // Only the native close here: focus goes back to the card's Open, which the SKU panel then returns to. The state
    // change waits for the close event, so the link is still mounted when its own click handler runs.
    if (link && e.button === 0 && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey) dialog.current?.close();
  }
  const Detail = def?.Detail;
  return (
    <dialog ref={dialog} className={styles.detail} aria-labelledby="home-detail-title" onClose={() => def && onClose()}
      onClickCapture={onClickCapture} onClick={(e) => { if (e.target === e.currentTarget) close(); }}>
      {def && Detail && (
        <div className={styles.detailInner}>
          <header className={styles.detailHead}>
            <div>
              <h2 id="home-detail-title" tabIndex={-1} autoFocus>{def.title}</h2>
              <p>{def.question}{def.period && <> {periodLabel}.</>}</p>
            </div>
            <IconButton kind="ghost" size="md" label="Close" align="left" onClick={close}><Close /></IconButton>
          </header>
          <div className={styles.detailBody}><Detail /></div>
        </div>
      )}
    </dialog>
  );
}
