"use client";

import { Button } from "@f0rge/ui";
import { ArrowUpRight, Box, Minus, Plus, RotateCcw, Scan } from "lucide-react";
import Image from "next/image";
import { useRouter } from "next/navigation";
import { useEffect, useRef, useState } from "react";
import { BrandMark } from "@/components/wordmark";
import room from "../room.module.css";
import type { Study } from "./products";
import type { Controls, View } from "./stage";
import styles from "./study-tour.module.css";

type Props = { study: Study; sku?: string | null; expanded: boolean; back: () => void };

export function StudyTour({ study, sku, expanded, back }: Props) {
  const router = useRouter();
  const canvas = useRef<HTMLCanvasElement>(null);
  const controls = useRef<Controls | undefined>(undefined);
  const { primary, companion } = study;
  const initial = companion && companion.sku === sku ? "companion" : "room";
  const [view, setView] = useState<View>(initial);
  const [status, setStatus] = useState<"opening" | "ready" | "failed">("opening");
  const current = view === "companion" && companion ? companion : primary;
  const opening = status === "opening";

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const failed = () => {
      if (signal.aborted) return;
      setStatus("failed");
      controller.abort();
    };
    async function open() {
      const { mountStudy } = await import("./stage");
      if (signal.aborted) return;
      controls.current = await mountStudy(canvas.current!, study, initial, signal, failed);
      if (!signal.aborted) setStatus("ready");
    }
    open().catch(failed);
    return () => {
      controller.abort();
      controls.current = undefined;
    };
  }, [study, initial]);

  function focus(next: View) {
    setView(next);
    controls.current?.focus(next);
  }
  function visit() {
    if (current.sku === sku) return back();
    if (expanded) router.replace(current.href);
    else router.push(current.href);
  }

  return <div className={styles.study}>
    <div className={room.experience}>
      <canvas ref={canvas} className={styles.scene} data-expanded={expanded} tabIndex={status === "ready" ? 0 : -1}
        aria-label={study.design.name + ". Drag or use arrow keys to rotate. Use plus and minus to zoom."}
        onKeyDown={(event) => {
          const api = controls.current;
          if (!api) return;
          switch (event.key) {
            case "ArrowLeft": api.orbit(-.17, 0); break;
            case "ArrowRight": api.orbit(.17, 0); break;
            case "ArrowUp": api.orbit(0, .1); break;
            case "ArrowDown": api.orbit(0, -.1); break;
            case "+":
            case "=": api.zoom(.82); break;
            case "-": api.zoom(1.22); break;
            default: return;
          }
          event.preventDefault();
        }} />
      {status !== "ready" && current.photo && <Image className={room.poster} unoptimized fill src={current.photo} alt={current.name} />}
      {opening && <div className={room.loader} data-loading="true" role="status">
        <span className="sr-only">Opening {study.design.name}…</span>
        <div className={room.glass} aria-hidden="true">
          <BrandMark loading="eager" />
          <div className={room.dots}><i /><i /><i /></div>
        </div>
      </div>}
      {status === "failed" && <div className={room.message} role="status">
        3D is unavailable on this device. <button className="underline" onClick={back}>Back to product</button>
      </div>}
      {status === "ready" && <>
        <div className={styles.zoom}>
          <Button aria-label="Zoom in" variant="ghost" size="icon" onClick={() => controls.current?.zoom(.8)}><Plus /></Button>
          <Button aria-label="Zoom out" variant="ghost" size="icon" onClick={() => controls.current?.zoom(1.25)}><Minus /></Button>
          <Button aria-label="Reset camera" variant="ghost" size="icon" onClick={() => focus(initial)}><RotateCcw /></Button>
        </div>
        <div className={styles.views} role="group" aria-label="Camera views">
          <Button variant="ghost" aria-pressed={view === "room"} onClick={() => focus("room")}><Box />Room</Button>
          <Button variant="ghost" aria-pressed={view === "plan"} onClick={() => focus("plan")}><Scan />Above</Button>
          {([primary, companion] as const).map((piece, index) => {
            if (!piece) return null;
            const key = index ? "companion" : "primary";
            return <Button key={key} variant="ghost" aria-pressed={view === key} aria-label={"Focus on " + piece.name}
              onClick={() => focus(key)}>{piece.name.split(" ")[0]}</Button>;
          })}
        </div>
      </>}
    </div>
    <div className={styles.details}>
      <div aria-live="polite">
        <p className="text-sm font-semibold">{current.name}</p>
        <p className="text-xs text-muted-foreground">{current.price} · Illustrative scale and finish</p>
      </div>
      {current.sku !== sku && <Button variant="outline" onClick={visit}>View product <ArrowUpRight /></Button>}
    </div>
  </div>;
}
