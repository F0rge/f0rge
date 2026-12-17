"use client";
// The Home page: each person's saved arrangement of widgets, the header, customising and the side panel.
import { Button, ContentSwitcher, InlineNotification, SelectItem, Select, SkeletonText, Switch } from "@carbon/react";
import { Add, Close, Delivery, Edit, Location, Money, Purchase } from "@carbon/icons-react";
import { useRouter } from "next/navigation";
import { useLayoutEffect, useEffect, useMemo, useRef, useState } from "react";
import { shortDate } from "@/app/home-performance-data";
import { LoadingRegion } from "@/components/page-loading";
import { canRaisePo, canReceive, canUseTill } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { formatDate, localIsoDate } from "@/lib/dates";
import type { WidgetDef, WidgetKey } from "../contract";
import { HomePeriodProvider, useHomeLayout, useHomePerformance, useHomePeriod } from "../queries";
import { WIDGETS } from "../widgets/registry";
import { GAP_PX, ROW_PX, SIZE_NAME, reduced, useArranging, useFlip, type Page } from "./arrange";
import { Card } from "./card";
import { DetailPanel } from "./detail";
import { addAtSlot } from "./drop";
import { defaultPage, merge, resolve } from "./layout";
import { Library } from "./library";
import { COLS, holes, insert, pack, rowCount, type Item, type Mode } from "./pack";
import styles from "./shell.module.css";

const BY_KEY = new Map(WIDGETS.map((w) => [w.key, w] as const));
const def = (key: WidgetKey) => BY_KEY.get(key) as WidgetDef;
const phoneRows = (key: WidgetKey) => BY_KEY.get(key)?.phoneRows;
type Toast = { text: string; undo?: () => void; id: number };
let toasts = 0;
/** A new id restarts the toast's entrance for a second message. */
const toastOf = (text: string, undo?: () => void): Toast => ({ text, undo, id: ++toasts });
const listWords = (names: string[]) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);

export function HomeDashboard() {
  return <HomePeriodProvider><Dashboard /></HomePeriodProvider>;
}

/** The period and location the sales widgets follow. Drawn only beside one of them, so nobody else asks for sales. */
function PeriodLabel() {
  const { days, locationId } = useHomePeriod();
  const name = useHomePerformance().data?.locations.find((l) => l.location_id === locationId)?.name;
  return `Last ${days} days${locationId && name ? `, ${name}` : ""}`;
}

function PeriodControls({ following }: { following: string[] }) {
  const { days, setDays, locationId, setLocationId } = useHomePeriod();
  const { data } = useHomePerformance();
  const locations = data?.locations ?? [];
  const daily = data?.current.daily ?? [];
  const range = daily.length ? `${shortDate(daily[0].date)} to ${shortDate(daily.at(-1)!.date)}` : "";
  return (
    <div className={styles.period} role="group" aria-label="Period and location for the sales widgets">
      <span className={styles.periodLabel}>{listWords(following)} show</span>
      <div className={styles.location}>
        <Location size={16} aria-hidden="true" />
        <Select id="home-location" size="sm" labelText="Location" hideLabel value={locationId} disabled={!locations.length} onChange={(e) => setLocationId(e.target.value)}>
          <SelectItem value="" text="All locations" />
          {locations.map((l) => l.location_id && <SelectItem key={l.location_id} value={l.location_id} text={l.name} />)}
        </Select>
      </div>
      <ContentSwitcher size="sm" aria-label="Period" className={styles.switcher} selectedIndex={days === 7 ? 0 : 1} onChange={({ index }) => setDays(index === 0 ? 7 : 30)}>
        <Switch text="7 days" /><Switch text="30 days" />
      </ContentSwitcher>
      {range && <span className={styles.range}>{range}</span>}
    </div>
  );
}

function Dashboard() {
  const router = useRouter();
  const { user } = useAuth();
  const { layout, isError: loadError, refetch, save, failedSave } = useHomeLayout();
  const allowed = useMemo(() => WIDGETS.filter((w) => w.allowed(user)), [user]);
  const { kept, shown: order } = useMemo(() => resolve(layout?.widgets, WIDGETS, allowed), [layout?.widgets, allowed]);
  const loading = !layout && !loadError;
  /** Without the saved page nothing is saved, so the one on the server is never overwritten by the default. */
  const canArrange = Boolean(layout);
  const [customising, setCustomising] = useState(false);
  const [libraryOpen, setLibraryOpen] = useState(false);
  /** The page is always laid out at its rest width; with the library open it is drawn smaller, never rearranged. */
  const [geo, setGeo] = useState<{ restW: number; scale: number; rest: Exclude<Mode, "list"> }>({ restW: 0, scale: 1, rest: "wide" });
  const mode: Mode = customising && geo.rest === "narrow" ? "list" : geo.rest;
  const scale = geo.scale;
  const [toast, setToast] = useState<Toast | null>(null);
  const [failureSeen, setFailureSeen] = useState<number | null>(null);
  const [flash, setFlash] = useState<WidgetKey | null>(null);
  const [detail, setDetail] = useState<WidgetKey | null>(null);
  const [announce, setAnnounce] = useState("");
  const [slotTarget, setSlotTarget] = useState<{ c: number; r: number } | null>(null);

  const root = useRef<HTMLDivElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const customiseButton = useRef<HTMLButtonElement>(null);
  const focusAfter = useRef<string | null>(null);
  const pickUpAfter = useRef<WidgetKey | null>(null);
  const focus = (selector: string) => { focusAfter.current = selector; };
  const capture = useFlip(root, scale);

  // ---------- saving ----------
  function store(next: Item[]) {
    save({ widgets: merge(kept, order, next) });
  }
  /** Puts back the page as saved before a change, from the change's Undo. */
  function undoTo(before: Item[] | null) {
    return () => { capture(); save({ widgets: before }); setToast(null); };
  }
  function commit(next: Item[], text?: string) {
    const before = layout?.widgets ?? null;
    capture();
    store(next);
    if (text) setToast(toastOf(text, undoTo(before)));
  }
  function added(key: WidgetKey, next: Item[]) {
    const before = layout?.widgets ?? null;
    capture();
    store(next);
    setFlash(key);
    setToast(toastOf(`Added ${def(key).title}.`, undoTo(before)));
  }

  const page: Page = { order, mode, scale };
  const arranging = useArranging({
    root, grid, page, phoneRows, capture, focus,
    title: (key) => def(key).title, sizes: (key) => def(key).sizes, sizeOf: (key) => def(key).size,
    announce: setAnnounce,
    onChange: store,
    onAdd: (next, key) => added(key, next),
    onLiftAtRest: () => { setCustomising(true); setLibraryOpen(false); },
  });
  const { preview, lifted, position, ghostRef } = arranging;

  const shown = preview ?? order;
  const boxes = pack(loading ? defaultPage(allowed) : shown, mode, phoneRows);
  const rows = Math.max(1, rowCount(boxes));
  const rowPx = ROW_PX[mode === "list" ? "list" : "grid"];
  const gridH = rows * rowPx + (rows - 1) * GAP_PX;
  const on = useMemo(() => new Set(order.map((i) => i.key)), [order]);
  const holeKey = lifted && (lifted.kind === "move" || lifted.kind === "new") && preview ? lifted.key : null;

  // ---------- grid width decides the layout ----------
  // Rest width = main's content width as if no panel took its right side (its margin is the panel).
  useLayoutEffect(() => {
    const el = wrap.current;
    const main = el?.closest("main");
    if (!el || !main) return;
    const measure = () => {
      const cs = getComputedStyle(main);
      const restW = main.clientWidth + parseFloat(cs.marginRight) - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
      const scale = Math.max(0.6, Math.min(1, el.clientWidth / restW));
      const rest = restW >= 880 ? "wide" : restW >= 520 ? "mid" : "narrow";
      setGeo((g) => (g.restW === restW && Math.abs(g.scale - scale) < 0.002 && g.rest === rest ? g : { restW, scale, rest }));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    ro.observe(main);
    return () => ro.disconnect();
  }, []);

  useLayoutEffect(() => {
    if (!focusAfter.current) return;
    const el = root.current?.querySelector<HTMLElement>(focusAfter.current) ?? (focusAfter.current === "customise" ? customiseButton.current : null);
    if (el && document.activeElement !== el) el.focus({ preventScroll: true });
    if (el) focusAfter.current = null;
  });

  // ---------- page changes ----------
  function moveTo(key: WidgetKey, to: number | "earlier" | "later") {
    const i = order.findIndex((x) => x.key === key);
    const k = to === "earlier" ? i - 1 : to === "later" ? i + 1 : to;
    if (k < 0 || k >= order.length || k === i) return;
    const next = insert(order.filter((x) => x.key !== key), k, order[i]);
    commit(next);
    setAnnounce(position(next, key));
    focus(customising ? `[data-flip="${key}"]` : `[data-flip="${key}"] [data-open]`);
  }
  function resize(key: WidgetKey, size: Item["size"]) {
    commit(order.map((x) => (x.key === key ? { ...x, size } : x)));
    setAnnounce(`${def(key).title} is now ${SIZE_NAME[size].toLowerCase()}.`);
  }
  function remove(key: WidgetKey) {
    const i = order.findIndex((x) => x.key === key);
    const next = order.filter((x) => x.key !== key);
    const neighbour = next[i] ?? next[i - 1];
    commit(next, `Removed ${def(key).title}.`);
    focus(neighbour ? (customising ? `[data-flip="${neighbour.key}"]` : `[data-flip="${neighbour.key}"] [data-open]`) : customising ? "[data-done]" : "customise");
  }
  /** From the library: at the slot picked on the page, else at the end. */
  function add(key: WidgetKey) {
    const item = { key, size: def(key).size };
    const next = slotTarget ? addAtSlot(order, item, slotTarget, mode, phoneRows) : [...order, item];
    setSlotTarget(null);
    added(key, next);
  }
  function reset() {
    const before = layout?.widgets ?? null;
    capture();
    save({ widgets: null });
    setToast(toastOf("Page reset to the default widgets.", undoTo(before)));
  }
  useEffect(() => {
    if (!flash) return;
    root.current?.querySelector(`[data-flip="${flash}"]`)?.scrollIntoView({ block: "nearest", behavior: reduced() ? "auto" : "smooth" });
    const t = setTimeout(() => setFlash(null), 1600);
    return () => clearTimeout(t);
  }, [flash]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 8000);
    return () => clearTimeout(t);
  }, [toast]);

  function startCustomising(byKeyboard = false) {
    setCustomising(true);
    setLibraryOpen(window.matchMedia("(min-width: 64rem)").matches);
    if (byKeyboard) focus("[data-done]"); // the Customise button is gone; a mouse user needs no focus ring on Done
  }
  function done() {
    arranging.finish();
    setCustomising(false);
    setLibraryOpen(false);
    setSlotTarget(null);
    focus("customise");
  }
  // "Move" from a card's menu at rest: into Customise with that card picked up.
  useEffect(() => {
    const key = pickUpAfter.current;
    if (!customising || !key) return;
    pickUpAfter.current = null;
    root.current?.querySelector<HTMLElement>(`[data-flip="${key}"]`)?.focus();
    arranging.pickUp(key);
  }, [customising]); // eslint-disable-line react-hooks/exhaustive-deps

  function closeDetail() {
    const key = detail;
    setDetail(null);
    if (key) root.current?.querySelector<HTMLElement>(`[data-flip="${key}"] [data-open]`)?.focus();
  }

  const shortcuts = [
    { title: "New sale", icon: Money, href: "/till", allowed: canUseTill(user) },
    { title: "Purchase order", icon: Purchase, href: "/purchase-orders?new=1", allowed: canRaisePo(user) },
    { title: "Receive stock", icon: Delivery, href: "/receive", allowed: canReceive(user) },
  ].filter((s) => s.allowed);
  const following = loading ? [] : order.filter((i) => def(i.key).period).map((i) => def(i.key).title);
  const periodLabel = <PeriodLabel />;
  const lift = lifted?.kind === "move" ? lifted : null;
  const failed = failedSave !== null && failedSave !== failureSeen;
  const shownToast = failed ? { text: "Couldn’t save your page. It is back to how it was saved.", id: 0, undo: undefined } : toast;

  return (
    <div ref={root} className={`${styles.page} ${customising ? styles.customising : ""} ${libraryOpen && customising ? styles.libraryOpen : ""} ${lifted && lifted.kind !== "key" ? styles.grabbing : ""}`}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || !customising || arranging.busy() || e.defaultPrevented) return;
        if ((e.target as HTMLElement).closest("[role=menu], dialog")) return;
        e.preventDefault();
        done();
      }}>
      <header className={styles.head}>
        <div>
          <h1 className="cds--type-heading-05">Home</h1>
          <p className={styles.date}>{formatDate(localIsoDate())}</p>
        </div>
        {customising ? (
          <div key="edit" className={styles.actions}>
            {!libraryOpen && <Button kind="ghost" size="md" renderIcon={Add} onClick={() => setLibraryOpen(true)}>Add widgets</Button>}
            <Button kind="ghost" size="md" onClick={reset}>Reset</Button>
            <Button kind="primary" size="md" data-done onClick={done}>Done</Button>
          </div>
        ) : (
          <div key="rest" className={`${styles.actions} ${styles.restActions}`}>
            {shortcuts.map((s, i) => (
              <Button key={s.href} kind={i === 0 ? "primary" : "ghost"} size="md" renderIcon={s.icon} onClick={() => router.push(s.href)}>{s.title}</Button>
            ))}
            {canArrange && <Button ref={customiseButton} kind="tertiary" size="md" renderIcon={Edit} className={styles.customise} onClick={(e) => startCustomising(e.detail === 0)}>Customise</Button>}
          </div>
        )}
      </header>

      {loadError && !layout && (
        <div className={styles.loadError}>
          <InlineNotification kind="error" lowContrast hideCloseButton title="Couldn’t load your page."
            subtitle="This is the default page. Yours is kept and comes back once it loads." />
          <Button kind="tertiary" size="sm" onClick={() => void refetch()}>Try again</Button>
        </div>
      )}

      {customising ? (
        <p className={styles.hint}>
          {mode === "list" ? <span>Touch and hold a row, then drag it.</span> : <>
            <span className={styles.fine}>Drag a card to move it. Drag its right edge to change its size.</span>
            <span className={styles.coarse}>Touch and hold a card, then drag it.</span>
          </>}
          {" Changes save as you go."}
        </p>
      ) : following.length > 0 && <PeriodControls following={following} />}

      <div ref={wrap} className={styles.gridWrap} style={{ height: gridH * scale }}>
        <div ref={grid} className={styles.grid} data-grid data-mode={mode} data-zoomed={scale < 1 || undefined}
          style={{ width: geo.restW || "100%", transform: scale < 1 ? `scale(${scale})` : undefined, gridTemplateColumns: `repeat(${COLS[mode]}, minmax(0, 1fr))`, gridTemplateRows: `repeat(${rows}, ${rowPx}px)`, ["--inv" as string]: 1 / scale }}>
          {loading ? (
            <LoadingRegion label="Loading your home page" className={styles.loading}>
              {[...boxes.values()].map((b) => (
                <div key={b.key} className={styles.card} aria-hidden="true" style={{ gridColumn: `${b.c + 1} / span ${b.w}`, gridRow: `${b.r + 1} / span ${b.h}` }}>
                  <SkeletonText heading width="40%" />
                  <SkeletonText paragraph lineCount={b.h * 2} />
                </div>
              ))}
            </LoadingRegion>
          ) : order.map((item, i) => {
            const d = def(item.key);
            const b = boxes.get(item.key);
            const dragged = lift?.key === item.key;
            const style = dragged
              ? { position: "absolute" as const, left: lift.left, top: lift.top, width: lift.w, height: lift.h, zIndex: 8000, transformOrigin: lift.origin, transform: "scale(1.02)" }
              : b ? { gridColumn: `${b.c + 1} / span ${b.w}`, gridRow: `${b.r + 1} / span ${b.h}` } : { display: "none" };
            return (
              <Card key={item.key} def={d} size={item.size} shownSize={shown.find((x) => x.key === item.key)?.size ?? item.size}
                index={i} count={order.length} mode={mode} customising={customising} canArrange={canArrange}
                held={dragged || (lifted?.kind === "key" && lifted.key === item.key)} dragged={dragged} flash={flash === item.key}
                style={style} periodLabel={periodLabel}
                onPointerDown={(e) => {
                  const t = e.target as HTMLElement;
                  const edge = t.closest<HTMLElement>("[data-resize]");
                  if (!edge && t.closest("button, a, input, select, label, [role=menu]")) return;
                  if (!customising && (!canArrange || !t.closest("[data-head]"))) return;
                  arranging.arm(e, { kind: edge ? "resize" : "move", key: item.key, rest: !customising, corner: edge?.dataset.resize === "corner" });
                }}
                onKeyDown={(e) => customising && arranging.onCardKey(e, item.key)}
                onBlur={(e) => arranging.onCardBlur(e, item.key)}
                onMove={(to) => moveTo(item.key, to)} onResize={(s) => resize(item.key, s)} onRemove={() => remove(item.key)}
                onPickUp={() => { pickUpAfter.current = item.key; setCustomising(true); }}
                onCustomise={() => startCustomising(true)} onOpen={() => setDetail(item.key)} />
            );
          })}
          {holeKey && boxes.get(holeKey) && (() => {
            const b = boxes.get(holeKey)!;
            return <div className={styles.placeholder} data-flip="__hole" aria-hidden="true" style={{ gridColumn: `${b.c + 1} / span ${b.w}`, gridRow: `${b.r + 1} / span ${b.h}` }} />;
          })()}
          {customising && mode !== "list" && on.size < allowed.length && holes(boxes, mode).map((h) => (
            <button key={`${h.c}-${h.r}`} type="button" className={styles.slot} tabIndex={-1} aria-hidden="true"
              data-picked={(slotTarget?.c === h.c && slotTarget.r === h.r) || undefined}
              style={{ gridColumn: `${h.c + 1} / span ${h.w}`, gridRow: `${h.r + 1} / span ${h.h}` }}
              onClick={() => { setSlotTarget({ c: h.c, r: h.r }); setLibraryOpen(true); }}>
              <Add size={16} />{h.w >= 3 && <span>{lifted ? "Drop a widget here" : slotTarget?.c === h.c && slotTarget.r === h.r ? "Adds here" : "Add a widget"}</span>}
            </button>
          ))}
          {!loading && !order.length && (
            <div className={styles.empty} style={{ gridColumn: "1 / -1" }}>
              <p>Your home page is empty.</p>
              {canArrange && <Button kind="tertiary" size="sm" renderIcon={Add} onClick={() => { setCustomising(true); setLibraryOpen(true); }}>Add widgets</Button>}
            </div>
          )}
        </div>
      </div>
      <p id="home-move-help" hidden>Press Space to pick it up, arrow keys to move it, Space to drop it. Escape puts it back.</p>
      <div className={styles.srOnly} aria-live="assertive" aria-atomic="true">{announce}</div>

      {lifted?.kind === "new" && (
        <div ref={ghostRef} className={styles.ghost} data-flip={lifted.key} aria-hidden="true"
          style={{ left: lifted.left, top: lifted.top, width: lifted.w, height: lifted.h, transform: "scale(1.02)" }}>
          <strong>{def(lifted.key).title}</strong>
          <span>{preview ? "Release to add it here" : "Drop it on the page"}</span>
        </div>
      )}

      {customising && libraryOpen && (
        <Library widgets={allowed} on={on} onAdd={add} onRemove={remove} onClose={() => setLibraryOpen(false)}
          onGrab={(e, key) => { if (!(e.target as HTMLElement).closest("button")) arranging.arm(e, { kind: "new", key }); }} />
      )}

      <DetailPanel def={detail ? def(detail) : null} periodLabel={periodLabel} onClose={closeDetail} />

      {shownToast && (
        <div key={shownToast.id} className={styles.toast} role={failed ? "alert" : "status"}>
          <span>{shownToast.text}</span>
          {shownToast.undo && <button type="button" onClick={shownToast.undo}>Undo</button>}
          <button type="button" aria-label="Dismiss" onClick={() => (failed ? setFailureSeen(failedSave) : setToast(null))}><Close size={16} /></button>
        </div>
      )}
    </div>
  );
}
