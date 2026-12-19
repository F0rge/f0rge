"use client";

import { Button } from "@f0rge/ui";
import {
  ArrowUpRight, Box, CircleHelp, Eye, EyeOff, LayoutGrid,
  Minus, Moon, Plus, RotateCcw, Scan, ScanSearch, Sun, X,
} from "lucide-react";
import Image from "next/image";
import { useRouter } from "next/navigation";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { BrandMark } from "@/components/wordmark";
import room from "../room.module.css";
import { type Angle, Gallery, Photographs, roomShots } from "./gallery";
import type { Study } from "./products";
import type { Controls, View } from "./stage";
import styles from "./study-tour.module.css";

type Props = { study: Study; sku?: string | null; expanded: boolean; back: () => void };

export function StudyTour({ study, sku, expanded, back }: Props) {
  const router = useRouter();
  const canvas = useRef<HTMLCanvasElement>(null);
  const controls = useRef<Controls | undefined>(undefined);
  const primaryPin = useRef<HTMLButtonElement>(null);
  const companionPin = useRef<HTMLButtonElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const help = useRef<HTMLDialogElement>(null);
  const { primary, companion, design } = study;
  const initial = companion && companion.sku === sku ? "companion" : "room";
  const [view, setView] = useState<View>(initial);
  const [close, setClose] = useState(false);
  const [evening, setEvening] = useState(false);
  const [pins, setPins] = useState(true);
  const [status, setStatus] = useState<"opening" | "ready" | "failed">("opening");
  const [lighting, setLighting] = useState(false);
  const current = view === "companion" && companion ? companion : primary;
  const pieces = view === "primary" || view === "companion";
  const ready = status === "ready";
  const opening = status === "opening";
  const [unavailable, setUnavailable] = useState<string[]>([]);
  const shots = roomShots(study).filter(({ src }) => !unavailable.includes(src));
  const poster = shots.find(({ angle }) => angle === (pieces ? view : evening ? "evening" : "day"))
    ?? shots[0] ?? { src: current.photos.find((src) => !unavailable.includes(src)), caption: current.name };
  const items = (["primary", "companion"] as const).filter((id) => study[id]);

  const restore = useEffectEvent((api: Controls) => {
    if (evening) api.lights(true);
    if (view !== initial || close) api.focus(view, close);
  });

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const failed = () => {
      if (signal.aborted) return;
      controls.current = undefined;
      setStatus("failed");
      controller.abort();
    };
    async function open() {
      const { mountStudy } = await import("./stage");
      if (signal.aborted) return;
      const api = await mountStudy(canvas.current!, study, initial, signal, failed, {
        primary: primaryPin.current, companion: companionPin.current,
      });
      if (signal.aborted) return;
      if (api) restore(api);
      if (signal.aborted) return;
      controls.current = api;
      setStatus("ready");
    }
    open().catch(failed);
    return () => {
      controller.abort();
      controls.current = undefined;
    };
  }, [study, initial]);

  useEffect(() => {
    if (!lighting || !ready) return;
    // Show the Glass loader before capturing the new reflection map.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        controls.current?.lights(evening);
        frame = requestAnimationFrame(() => setLighting(false));
      });
    });
    return () => cancelAnimationFrame(frame);
  }, [evening, lighting, ready]);

  useEffect(() => {
    if (ready && pieces) heading.current?.focus({ preventScroll: true });
  }, [ready, pieces, view]);

  function focus(next: View, detail = false) {
    setView(next);
    setClose(detail);
    controls.current?.focus(next, detail);
  }
  function visit() {
    if (expanded) router.replace(current.href);
    else router.push(current.href);
  }
  function switchLight(next: boolean) {
    if (next === evening) return;
    setEvening(next);
    setLighting(true);
  }
  function explore(angle: Angle) {
    switchLight(angle === "evening");
    if (angle === "primary" || angle === "companion") focus(angle, true);
    else focus("room");
    canvas.current?.focus({ preventScroll: true });
  }
  const link = current.sku !== sku && <Button className={styles.visit} onClick={visit}>View product <ArrowUpRight /></Button>;

  return <div className={styles.study}>
    <div className={styles.layout}>
      <div className={room.experience + " " + styles.viewport} data-expanded={expanded}>
        <canvas ref={canvas} className={styles.scene} data-expanded={expanded} tabIndex={ready ? 0 : -1}
          aria-label={design.name + ". Use arrows to rotate or pan, plus and minus to zoom and zero to reset."}
          onKeyDown={(event) => {
            const api = controls.current;
            if (!api || event.altKey || event.ctrlKey || event.metaKey) return;
            switch (event.key.toLowerCase()) {
              case "a": case "arrowleft": api.orbit(-.17, 0); break;
              case "d": case "arrowright": api.orbit(.17, 0); break;
              case "w": case "arrowup": api.orbit(0, .1); break;
              case "s": case "arrowdown": api.orbit(0, -.1); break;
              case "+": case "=": api.zoom(.82); break;
              case "-": api.zoom(1.22); break;
              case "0": focus(view); break;
              default: return;
            }
            event.preventDefault();
            event.stopPropagation();
          }} />
        {!ready && poster.src && <Image key={poster.src} className={room.poster} unoptimized fill src={poster.src} alt={poster.caption}
          onError={() => setUnavailable((previous) => [...previous, poster.src!])} />}
        {(opening || (lighting && ready)) && <div className={room.loader} data-loading="true" role="status">
          <span className="sr-only">Opening {opening ? design.name : evening ? "evening" : "daylight"}…</span>
          <div className={room.glass} aria-hidden="true">
            <BrandMark loading="eager" />
            <div className={room.dots}><i /><i /><i /></div>
          </div>
        </div>}
        {status === "failed" && <div className={styles.fallback} role="status">
          <strong>{current.name} · {current.price}</strong>
          <p>3D is unavailable on this device.</p>
          {!!shots.length && <p>Open the gallery to browse the room.</p>}
          <div>{link}<Button variant="link" onClick={back}>{expanded ? "Close tour" : "Back to product"}</Button></div>
        </div>}

        {/* The stills can open while the model and shaders are loading. */}
        <div className={styles.utilities}>
          {shots.length ? <Gallery shots={shots} explore={ready ? explore : undefined} />
            : <Photographs piece={current} compact />}
          {ready && <>
            <div className={styles.light} role="group" aria-label="Lighting">
              <Button variant="ghost" aria-label="Daylight" aria-pressed={!evening} onClick={() => switchLight(false)}>
                <Sun /><span>Daylight</span>
              </Button>
              <Button variant="ghost" aria-label="Evening" aria-pressed={evening} onClick={() => switchLight(true)}>
                <Moon /><span>Evening</span>
              </Button>
            </div>
            <div className={styles.tools}>
              {!pieces && <Button aria-label={pins ? "Hide product pins" : "Show product pins"} variant="ghost" size="icon"
                onClick={() => setPins(!pins)}>{pins ? <Eye /> : <EyeOff />}</Button>}
              <Button aria-label="Zoom out" variant="ghost" size="icon" onClick={() => controls.current?.zoom(1.25)}><Minus /></Button>
              <Button aria-label="Zoom in" variant="ghost" size="icon" onClick={() => controls.current?.zoom(.8)}><Plus /></Button>
              <Button aria-label="Reset camera" variant="ghost" size="icon" onClick={() => focus(view)}><RotateCcw /></Button>
              <Button aria-label="How to explore" variant="ghost" size="icon" aria-haspopup="dialog"
                onClick={() => help.current?.showModal()}><CircleHelp /></Button>
            </div>
          </>}
        </div>
        <div className={styles.pins} hidden={!ready || !pins || pieces}>
          {items.map((id) => <Button key={id} ref={id === "primary" ? primaryPin : companionPin}
            aria-label={"Focus on " + study[id]!.name} variant="ghost" size="icon" onClick={() => focus(id)}>
            <Plus /><span>{study[id]!.name}</span>
          </Button>)}
        </div>
        {ready && <>
          <div className={styles.shade} />
          <div className={styles.views} role="group" aria-label="Camera views">
            <Button variant="ghost" aria-pressed={view === "room"} onClick={() => focus("room")}><Box />Room</Button>
            <Button variant="ghost" aria-pressed={view === "plan"} onClick={() => focus("plan")}><Scan />Floor plan</Button>
            <Button variant="ghost" aria-label="Pieces" aria-pressed={pieces} onClick={() => focus(pieces ? view : "primary")}>
              <LayoutGrid />Pieces <small>{items.length}</small>
            </Button>
          </div>
          {view === "plan" && <div className={styles.caption}>
            Illustrative layout
            {items.map((id) => {
              const piece = study[id]!;
              const sizes = piece.measurements.filter(({ axis }) => axis !== "height");
              if (!sizes.length) return null;
              return <span key={id}><strong>{piece.name.split(" ")[0]}</strong> · {sizes.map(
                ({ axis, value, unit }) => axis + " " + value + " " + unit
              ).join(" · ")}</span>;
            })}
          </div>}
          {!pieces && link && <div className={styles.return}>{link}</div>}
          <dialog ref={help} className={styles.help} onCancel={(event) => event.stopPropagation()} aria-label="How to explore">
            <Button aria-label="Close guide" variant="ghost" size="icon" onClick={() => help.current?.close()}><X /></Button>
            <h2>Explore the room</h2>
            <p>Drag to look around. In the floor plan, drag to move across the room.</p>
            <p>Pinch or use + and − to zoom. Select a pin to inspect a piece and see its photographs.</p>
            <p>With the room in focus, use the arrow keys to move and 0 to reset the camera.</p>
          </dialog>
        </>}
      </div>
      {ready && pieces && <aside className={styles.details} aria-label="Product details">
        <div className={styles.selector}>
          {items.map((id) => <Button variant="ghost" key={id} aria-pressed={view === id}
            aria-label={"Focus on " + study[id]!.name} onClick={() => focus(id)}>
            {study[id]!.name.split(" ")[0]}
          </Button>)}
          <Button size="icon" variant="ghost" aria-label="Close product details" onClick={() => {
            focus("room");
            canvas.current?.focus({ preventScroll: true });
          }}><X /></Button>
        </div>
        <div className={styles.listing}>
          <Photographs piece={current} key={current.sku} />
          <div aria-live="polite">
            <h2 ref={heading} tabIndex={-1}>{current.name}</h2>
            <p>{current.price}</p>
            {!!current.measurements.length && <dl>
              {current.measurements.map(({ axis, value, unit }) =>
                <div key={axis}><dt>{axis}</dt><dd>{value} {unit}</dd></div>)}
            </dl>}
          </div>
        </div>
        <div className={styles.actions}>
          <Button variant="outline" aria-pressed={close} onClick={() => focus(view, !close)}>
            <ScanSearch />{close ? "Whole piece" : "Close-up"}
          </Button>
          {link}
        </div>
        <p className={styles.note}>Shape and finish are approximate in 3D.</p>
      </aside>}
    </div>
  </div>;
}
