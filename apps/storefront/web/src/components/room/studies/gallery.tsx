"use client";

import { Button } from "@f0rge/ui";
import { ChevronLeft, ChevronRight, Images, Maximize, X } from "lucide-react";
import Image from "next/image";
import { useRef, useState } from "react";
import type { Study, StudyPiece } from "./products";
import styles from "./study-tour.module.css";

export type Angle = "day" | "evening" | "primary" | "companion";
type Shot = { src: string; caption: string; angle?: Angle };

// The stills include the modelled companion. If it is unavailable in this
// catalogue, keep the same exact-finish boundary as the interactive scene.
export function roomShots({ design, primary, companion }: Study): Shot[] {
  if (design.companion && !companion) return [];
  const root = "/room/studies/" + design.sku;
  const shots: Shot[] = [
    { angle: "day", src: root + "/day.webp", caption: design.name + " · Daylight" },
    { angle: "evening", src: root + "/evening.webp", caption: design.name + " · Evening" },
    { angle: "primary", src: root + "/detail.webp", caption: primary.name + " · Detail" },
  ];
  if (companion) shots.push({ angle: "companion", src: root + "/companion.webp", caption: companion.name + " · Detail" });
  return shots;
}

export function Photographs({ piece, compact }: { piece: StudyPiece; compact?: boolean }) {
  const photos = piece.photos.map((src) => ({ src, caption: piece.name }));
  return <Gallery shots={photos} product={piece.name} thumbnail={!compact} />;
}

type GalleryProps = {
  shots: Shot[];
  product?: string;
  thumbnail?: boolean;
  explore?: (angle: Angle) => void;
};

export function Gallery({ shots: images, product, thumbnail, explore }: GalleryProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const [index, setIndex] = useState<number | null>(null);
  const [unavailable, setUnavailable] = useState<string[]>([]);
  const shots = images.filter(({ src }) => !unavailable.includes(src));
  if (!shots.length && index === null) return null;
  const position = shots.length ? (index ?? 0) % shots.length : 0;
  const shot = index === null ? null : shots[position];
  function skip(src: string) {
    setUnavailable((previous) => [...previous, src]);
  }
  const angle = shot?.angle;
  function step(delta: number) {
    if (!shots.length) return;
    setIndex((i) => ((i ?? 0) + delta + shots.length) % shots.length);
  }
  return <>
    {!!shots.length && <Button className={thumbnail ? styles.thumbnail : styles.gallery} variant="ghost"
      aria-label={product ? "Show photographs of " + product : "Render gallery"} aria-haspopup="dialog"
      onClick={() => { setIndex(0); dialog.current?.showModal(); }}>
      {thumbnail ? <><Image key={shots[0].src} unoptimized src={shots[0].src} alt="" fill onError={() => skip(shots[0].src)} /><Maximize /></> : <Images />}
    </Button>}
    <dialog ref={dialog} className={styles.photos} aria-label={product ? product + " photographs" : "Room renders"}
      onCancel={(event) => event.stopPropagation()} onClose={() => setIndex(null)} onKeyDown={(event) => {
        if (event.key === "ArrowLeft") step(-1);
        if (event.key === "ArrowRight") step(1);
      }}>
      {!shots.length && <p role="status">These images are unavailable. Please try again later.</p>}
      {shot && <Image key={shot.src} onError={() => skip(shot.src)} unoptimized width={1800} height={1200} src={shot.src} alt={shot.caption}
        onTouchStart={({ touches }) => {
          start.current = touches.length === 1 ? { x: touches[0].clientX, y: touches[0].clientY } : null;
        }}
        onTouchEnd={({ touches, changedTouches }) => {
          if (!start.current || touches.length) return;
          const dx = changedTouches[0].clientX - start.current.x;
          const dy = changedTouches[0].clientY - start.current.y;
          start.current = null;
          if (Math.abs(dx) > Math.max(40, Math.abs(dy) * 1.4)) step(-Math.sign(dx));
        }} />}
      <div>
        {shots.length > 1 && <>
          <Button size="icon" variant="ghost" aria-label="Previous image" onClick={() => step(-1)}><ChevronLeft /></Button>
          <span aria-live="polite">{shot?.caption} · {position + 1} / {shots.length}</span>
          <Button size="icon" variant="ghost" aria-label="Next image" onClick={() => step(1)}><ChevronRight /></Button>
        </>}
        {angle && explore && <Button className={styles.explore} onClick={() => {
          dialog.current?.close();
          explore(angle);
        }}>Explore in 3D</Button>}
        <Button size="icon" variant="ghost" aria-label="Close photographs" onClick={() => dialog.current?.close()}><X /></Button>
      </div>
    </dialog>
  </>;
}
