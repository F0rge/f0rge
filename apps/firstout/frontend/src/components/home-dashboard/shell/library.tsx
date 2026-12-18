"use client";
// The widgets a person may add, shown while customising. A side panel, a bottom sheet on a phone.
import { Button, IconButton } from "@carbon/react";
import { Add, CheckmarkFilled, Close } from "@carbon/icons-react";
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import type { Size, WidgetDef, WidgetKey } from "../contract";
import styles from "./shell.module.css";

const GROUPS = ["Buying", "Sales", "Stock", "Money"] as const;
/** The body box each size is drawn for, at a 1120px page. The library shows l at the m box, like a phone does. */
const NATURAL: Record<Size, [number, number]> = { s: [250, 96], m: [528, 264], l: [528, 264] };

/** A real, live, scaled-down body. Mounted the first time it scrolls into view. */
function Mini({ def, panel }: { def: WidgetDef; panel: HTMLElement | null }) {
  const ref = useRef<HTMLDivElement>(null);
  const [seen, setSeen] = useState(false);
  const [scale, setScale] = useState(0.5);
  const [w, h] = NATURAL[def.size];
  const pad = 32; // the card's own 16px padding, so the thumbnail reads as a small card edge to edge
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => { if (e.isIntersecting) { setSeen(true); io.disconnect(); } }, { root: panel, rootMargin: "200px" });
    io.observe(el);
    const ro = new ResizeObserver(() => setScale(el.clientWidth / (w + pad)));
    ro.observe(el);
    return () => { io.disconnect(); ro.disconnect(); };
  }, [panel, w]);
  const Body = def.Body;
  return (
    <div ref={ref} className={styles.mini} aria-hidden="true" inert style={{ height: Math.round((h + pad) * scale) + 2 }}>
      {seen && (
        <div className={styles.miniBox} style={{ width: w, height: h, transform: `scale(${scale})` }}>
          <Body size={def.size} />
        </div>
      )}
    </div>
  );
}

export function Library({ widgets, on, onAdd, onRemove, onClose, onGrab }: {
  /** Only the widgets this person may see. */
  widgets: WidgetDef[];
  on: Set<WidgetKey>;
  onAdd: (key: WidgetKey) => void;
  onRemove: (key: WidgetKey) => void;
  onClose: () => void;
  onGrab: (e: ReactPointerEvent<HTMLElement>, key: WidgetKey) => void;
}) {
  const [panel, setPanel] = useState<HTMLElement | null>(null);
  return (
    <aside ref={setPanel} className={styles.library} aria-labelledby="home-library-title" data-library>
      <div className={styles.libraryHead}>
        <div>
          <h2 id="home-library-title">Widgets</h2>
          <p>Add one, or drag it onto the page.</p>
        </div>
        <IconButton kind="ghost" size="md" label="Close widgets" align="left" onClick={onClose}><Close /></IconButton>
      </div>
      <div className={styles.libraryScroll}>
        {GROUPS.filter((group) => widgets.some((w) => w.group === group)).map((group) => (
          <section key={group} aria-labelledby={`home-lib-${group}`} className={styles.libraryGroup}>
            <h3 id={`home-lib-${group}`}>{group}</h3>
            <ul>
              {widgets.filter((w) => w.group === group).map((def) => {
                const added = on.has(def.key);
                return (
                  <li key={def.key} className={styles.entry} data-added={added || undefined} data-entry={def.key}
                    onPointerDown={added ? undefined : (e) => onGrab(e, def.key)}>
                    <Mini def={def} panel={panel} />
                    <div className={styles.entryText}>
                      <strong>{def.title}</strong>
                      <span>{def.question}</span>
                    </div>
                    <div className={styles.entryAction}>
                      {added ? (
                        <>
                          <span className={styles.onPage}><CheckmarkFilled size={16} aria-hidden="true" />On your page</span>
                          <Button kind="ghost" size="sm" aria-label={`Remove ${def.title} from your page`} onClick={() => onRemove(def.key)}>Remove</Button>
                        </>
                      ) : (
                        <Button kind="tertiary" size="sm" renderIcon={Add} aria-label={`Add ${def.title}`} onClick={() => onAdd(def.key)}>Add</Button>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
    </aside>
  );
}
