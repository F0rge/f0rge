"use client";

import Image from "next/image";
import { Button, cn } from "@f0rge/ui";
import { ChevronLeft, ChevronRight, Maximize, Play, X } from "lucide-react";
import { useRef, useState, type TouchEvent } from "react";
import { ProductFilm } from "../product-film";
import type { Film } from "../product-films";
import styles from "./gallery.module.css";

type GalleryProps = {
  title: string;
  variantTitle?: string | null;
  film?: Film;
  images: string[];
  index: number;
  select: (index: number) => void;
  active: boolean;
};

export function RoomGallery({ title, variantTitle, film, images, index, select, active }: GalleryProps) {
  const [failed, setFailed] = useState(false);
  const [showFilm, setShowFilm] = useState(false);
  const thumbnails = useRef<HTMLDivElement>(null);
  const photos = useRef<HTMLDialogElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const description = variantTitle && variantTitle !== "Default" ? `${title}, ${variantTitle}` : title;
  const imageLabel = `${description}, view ${index + 1} of ${images.length}`;

  // Keep the original photo indexes for analytics, zoom and recovery after a failed film.
  const availableFilm = failed ? undefined : film;
  const items: Array<{ src: string; label: string; photo?: number }> = images.map((src, photo) => ({
    src, photo, label: `Show image ${photo + 1} of ${images.length}`,
  }));
  if (availableFilm) items.splice(1, 0, {
    src: availableFilm.tiles[availableFilm.poster], label: `Show the ${availableFilm.name} film`,
  });
  const watching = !!availableFilm && showFilm;
  const position = items.findIndex((item) => item.photo === (watching ? undefined : index));

  function choose(i: number, focus = false) {
    const { photo } = items[i];
    setShowFilm(photo === undefined);
    if (photo !== undefined) select(photo);
    const rail = thumbnails.current;
    if (!rail) return;
    const button = rail.children[i] as HTMLElement;
    if (focus) button.focus({ preventScroll: true });
    if (rail.scrollWidth > rail.clientWidth) rail.scrollLeft = button.offsetLeft + (button.offsetWidth - rail.clientWidth) / 2;
    if (rail.scrollHeight > rail.clientHeight) rail.scrollTop = button.offsetTop + (button.offsetHeight - rail.clientHeight) / 2;
  }

  function step(delta: number, focus = false) {
    if (photos.current?.open) {
      const next = (index + delta + images.length) % images.length;
      if (images.length > 1) choose(items.findIndex((item) => item.photo === next));
    } else if (items.length > 1) {
      choose((position + delta + items.length) % items.length, focus);
    }
  }

  function hideFilm() {
    if (watching && active) {
      thumbnails.current?.querySelector<HTMLButtonElement>(`[data-photo="${index}"]`)?.focus({ preventScroll: true });
    }
    setFailed(true);
  }

  const swipe = {
    onTouchStart(event: TouchEvent) {
      const touch = event.touches[0];
      const inFullFilm = !photos.current?.open && (event.target as Element).closest("dialog[open]");
      start.current = event.touches.length === 1 && !inFullFilm
        ? { x: touch.clientX, y: touch.clientY } : null;
    },
    onTouchEnd(event: TouchEvent) {
      if (!start.current || event.touches.length) return;
      const touch = event.changedTouches[0];
      const dx = touch.clientX - start.current.x;
      const dy = touch.clientY - start.current.y;
      start.current = null;
      if (Math.abs(dx) > Math.max(40, Math.abs(dy) * 1.4)) step(-Math.sign(dx));
    },
  };
  return (
    <section
      aria-label={availableFilm ? "Product gallery" : "Product photographs"}
      className={styles.gallery}
      onKeyDown={(event) => {
        if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
        if ((event.target as Element).closest("dialog") && !photos.current?.open) return;
        event.preventDefault();
        step(event.key === "ArrowRight" ? 1 : -1, true);
      }}
    >
      <div data-main-image className={styles.stage} {...swipe}>
        {!watching && <Button
          type="button"
          variant="ghost"
          aria-label={`Enlarge ${title} photograph`}
          aria-haspopup="dialog"
          className="size-full cursor-zoom-in border-0 p-0 focus-visible:ring-inset"
          onClick={() => photos.current?.showModal()}
        >
          <Image unoptimized src={images[index]} alt={imageLabel} width={1200} height={800}
            fetchPriority="high" className="size-full object-contain" />
          <span className={cn(styles.round, styles.zoom)}><Maximize aria-hidden="true" /></span>
        </Button>}
        {availableFilm && <ProductFilm film={availableFilm} title={title} shown={watching} obscured={!active} onFailure={hideFilm} />}
        {items.length > 1 && <>
          <Button type="button" variant="ghost" aria-label="Previous gallery item"
            className={cn(styles.round, styles.previous)} onClick={() => step(-1)}>
            <ChevronLeft aria-hidden="true" />
          </Button>
          <Button type="button" variant="ghost" aria-label="Next gallery item"
            className={cn(styles.round, styles.next)} onClick={() => step(1)}>
            <ChevronRight aria-hidden="true" />
          </Button>
          <span className={cn(styles.count, watching && styles.watching)} aria-live="polite" aria-atomic="true">
            <span aria-hidden="true">{position + 1} / {items.length}</span>
            <span className="sr-only">{watching ? `Film for ${description}` : `Image ${index + 1} of ${images.length} for ${description}`}</span>
          </span>
        </>}
      </div>
      {items.length > 1 && <div ref={thumbnails} role="group" aria-label="Product images" className={styles.thumbnails}>
        {items.map(({ src, photo, label }, i) => (
          <Button key={src} type="button" variant="ghost" aria-label={label} aria-pressed={i === position}
            data-photo={photo} onClick={() => choose(i)} className={styles.thumbnail}>
            <Image unoptimized src={src} alt="" width={160} height={160} loading="lazy"
              decoding="async" fetchPriority="low" className="absolute inset-0 size-full object-cover"
              onError={photo === undefined ? hideFilm : undefined} />
            {photo === undefined && <span className={styles.play}><Play aria-hidden="true" /></span>}
          </Button>
        ))}
      </div>}
      <dialog
        ref={photos}
        aria-label={`${title} photographs`}
        className="fixed inset-0 m-auto max-h-dvh max-w-full bg-background p-0 backdrop:bg-black/80"
      >
        <Image
          unoptimized
          src={images[index]}
          alt={imageLabel}
          width={1400}
          height={1400}
          className="max-h-[85dvh] w-full touch-pan-y touch-pinch-zoom object-contain"
          {...swipe}
        />
        <Button
          type="button"
          aria-label="Close photographs"
          className="absolute top-2 right-2 size-11 rounded-full"
          onClick={() => photos.current?.close()}
        >
          <X />
        </Button>
        {images.length > 1 && <div className="flex items-center justify-center gap-5 p-2">
          <Button
            type="button"
            variant="ghost"
            aria-label="Previous photograph"
            className="size-11"
            onClick={() => step(-1)}
          >
            <ChevronLeft />
          </Button>
          <span aria-live="polite">
            {index + 1} / {images.length}
          </span>
          <Button
            type="button"
            variant="ghost"
            aria-label="Next photograph"
            className="size-11"
            onClick={() => step(1)}
          >
            <ChevronRight />
          </Button>
        </div>}
      </dialog>
    </section>
  );
}
