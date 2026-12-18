"use client";
// One widget on the page: its header (title, summary, Open or the arranging controls) and its body.
import { IconButton, OverflowMenu, OverflowMenuItem } from "@carbon/react";
import { ArrowUpRight, Close, Draggable } from "@carbon/icons-react";
import type { CSSProperties, FocusEvent, KeyboardEvent, PointerEvent, ReactNode } from "react";
import type { Size, WidgetDef } from "../contract";
import { SIZE_NAME } from "./arrange";
import type { Mode } from "./pack";
import styles from "./shell.module.css";

export function Card({ def, size, shownSize, index, count, mode, customising, canArrange, held, dragged, flash, style, periodLabel, onPointerDown, onKeyDown, onBlur, onMove, onResize, onRemove, onPickUp, onCustomise, onOpen }: {
  def: WidgetDef;
  /** Saved size, and the size drawn now (they differ while a resize is previewed). */
  size: Size;
  shownSize: Size;
  index: number;
  count: number;
  mode: Mode;
  customising: boolean;
  /** False while the saved page could not be read: nothing can be saved. */
  canArrange: boolean;
  /** Held by the keyboard or a pointer, and following the pointer. */
  held: boolean;
  dragged: boolean;
  flash: boolean;
  style: CSSProperties;
  periodLabel: ReactNode;
  onPointerDown: (e: PointerEvent<HTMLElement>) => void;
  onKeyDown: (e: KeyboardEvent<HTMLElement>) => void;
  onBlur: (e: FocusEvent<HTMLElement>) => void;
  onMove: (to: number | "earlier" | "later") => void;
  onResize: (size: Size) => void;
  onRemove: () => void;
  onPickUp: () => void;
  onCustomise: () => void;
  onOpen: () => void;
}) {
  const { key, title, Body, Summary } = def;
  const last = index === count - 1;
  return (
    <section data-flip={key} data-size={shownSize} data-lifted={dragged || undefined}
      className={`${styles.card} ${held ? styles.lifted : ""} ${flash ? styles.flash : ""}`}
      style={style} aria-labelledby={`home-t-${key}`}
      tabIndex={customising ? 0 : undefined}
      aria-roledescription={customising ? "movable widget" : undefined}
      aria-describedby={customising ? "home-move-help" : undefined}
      onPointerDown={onPointerDown} onKeyDown={onKeyDown} onBlur={onBlur}>
      <header className={styles.cardHead} data-head>
        {mode === "list" && <Draggable size={16} className={styles.grip} aria-hidden="true" />}
        <h2 id={`home-t-${key}`} className={styles.title}>{title}</h2>
        {def.period && <span className={styles.periodTag}>{periodLabel}</span>}
        {Summary && <span className={styles.summary}><Summary /></span>}
        <span className={styles.spacer} />
        {customising ? (
          <>
            {def.sizes.length > 1 && (
              <span className={styles.sizes} role="radiogroup" aria-label={`Size of ${title}`}>
                {def.sizes.map((s) => (
                  <button key={s} type="button" role="radio" aria-checked={size === s} aria-label={SIZE_NAME[s]} title={SIZE_NAME[s]}
                    onClick={() => size !== s && onResize(s)}>{s.toUpperCase()}</button>
                ))}
              </span>
            )}
            {mode !== "list" && (
              <OverflowMenu size="sm" flipped aria-label={`Arrange ${title}`} iconDescription={`Arrange ${title}`} className={styles.menu}>
                <OverflowMenuItem itemText="Move to start" disabled={index === 0} onClick={() => onMove(0)} />
                <OverflowMenuItem itemText="Move earlier" disabled={index === 0} onClick={() => onMove("earlier")} />
                <OverflowMenuItem itemText="Move later" disabled={last} onClick={() => onMove("later")} />
                <OverflowMenuItem itemText="Move to end" disabled={last} onClick={() => onMove(count - 1)} />
                {def.sizes.length > 1 && def.sizes.map((s, j) => (
                  <OverflowMenuItem key={s} hasDivider={j === 0} itemText={size === s ? `${SIZE_NAME[s]} (now)` : SIZE_NAME[s]} disabled={size === s} onClick={() => onResize(s)} />
                ))}
                <OverflowMenuItem hasDivider isDelete itemText="Remove" onClick={onRemove} />
              </OverflowMenu>
            )}
            <IconButton kind="ghost" size="sm" label={`Remove ${title}`} align="left" className={styles.remove} onClick={onRemove}><Close /></IconButton>
          </>
        ) : (
          <>
            {canArrange && (
              <OverflowMenu size="sm" flipped aria-label={`More for ${title}`} iconDescription={`More for ${title}`} className={styles.restMenu}>
                <OverflowMenuItem itemText="Move" onClick={onPickUp} />
                <OverflowMenuItem itemText="Customise page" onClick={onCustomise} />
                <OverflowMenuItem hasDivider isDelete itemText="Remove" onClick={onRemove} />
              </OverflowMenu>
            )}
            <button type="button" className={styles.open} data-open aria-label={`Open ${title}`} aria-haspopup="dialog" onClick={onOpen}>
              <span>Open</span><ArrowUpRight size={16} aria-hidden="true" />
            </button>
          </>
        )}
      </header>
      <div className={styles.body} inert={customising || undefined}><Body size={shownSize} /></div>
      {customising && def.sizes.length > 1 && (
        <>
          <span className={styles.edge} data-resize="edge" aria-hidden="true" title="Drag to resize" />
          <span className={styles.corner} data-resize="corner" aria-hidden="true" title="Drag to resize" />
        </>
      )}
    </section>
  );
}
