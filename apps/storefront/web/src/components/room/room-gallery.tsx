"use client";

import Image from "next/image";
import { Button, cn } from "@f0rge/ui";
import { Box, ChevronLeft, ChevronRight, Maximize, X } from "lucide-react";
import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref, type TouchEvent } from "react";
import { FilmTiles, ProductFilm } from "../product-film";
import type { Film } from "../product-films";
import type { Entry, Room } from "./room-data";
import { RoomDialog } from "./room-dialog";

export type RoomLauncher = { open: (button: HTMLButtonElement) => void };

type GalleryProps = {
  ref?: Ref<RoomLauncher>;
  children?: ReactNode;
  title: string;
  room?: { entry: Entry; listings: Room["listings"] };
  film?: Film;
  images: string[];
  index: number;
  select: (index: number) => void;
};

export function RoomGallery({ ref, children, title, room, film, images, index: photo, select }: GalleryProps) {
  const entry = room?.entry;
  const [exploring, setExploring] = useState(false);
  const [enlarged, setEnlarged] = useState(false);
  const [failed, setFailed] = useState(false);
  const [showFilm, setShowFilm] = useState(true);
  const available = !!film && !failed;
  const ribbon = available && showFilm;
  const index = ribbon ? 3 : photo;
  const thumbnails = useRef<HTMLDivElement>(null);
  const launcher = useRef<HTMLButtonElement>(null);
  function open(button: HTMLButtonElement) {
    if (!entry) return;
    launcher.current = button;
    window.history.pushState({ room: entry.id }, "", "#lounge");
    setExploring(true);
  }
  useImperativeHandle(ref, () => ({ open }));
  useEffect(() => {
    if (!entry) return;
    // Back and Forward should follow the same path as the visible controls.
    function restore(event: PopStateEvent) {
      const open = event.state?.room === entry?.id && location.hash === "#lounge";
      setExploring(open);
      if (exploring && !open) requestAnimationFrame(() => launcher.current?.focus({ preventScroll: true }));
    }
    window.addEventListener("popstate", restore);
    return () => window.removeEventListener("popstate", restore);
  }, [entry, exploring]);
  const photos = useRef<HTMLDialogElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const imageLabel = `${title}, view ${index + 1} of ${images.length}`;
  function choose(i: number) {
    // The film is a separate choice. Keep the original photo numbers for
    // analytics, zoom navigation and restoring the gallery on media failure.
    setShowFilm(i === -1);
    if (i !== -1) select(i);
    const rail = thumbnails.current;
    if (rail && rail.scrollWidth > rail.clientWidth) {
      const button = rail.children[i + Number(available)] as HTMLElement;
      rail.scrollLeft = button.offsetLeft + (button.offsetWidth - rail.clientWidth) / 2;
    }
  }
  function step(delta: number) {
    if (available && !photos.current?.open) {
      const count = images.length + 1;
      choose(((ribbon ? 0 : index + 1) + delta + count) % count - 1);
    } else {
      choose((index + delta + images.length) % images.length);
    }
  }
  const hideFilm = () => setFailed(true);
  const swipe = {
    onTouchStart(event: TouchEvent) {
      const touch = event.touches[0];
      start.current = event.touches.length === 1 ? { x: touch.clientX, y: touch.clientY } : null;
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
    <section aria-label={available ? "Product gallery" : "Product photographs"} className="min-w-0 self-start lg:sticky lg:top-24">
      <div
        data-main-image
        className={cn(
          "relative overflow-hidden bg-muted",
          entry ? "aspect-[1.45] rounded-2xl lg:aspect-[1.22]" : "aspect-square rounded-xl",
          ribbon && "bg-white [--line:clamp(2px,0.21vw,4px)]",
        )}
      >
        <div className={cn("absolute inset-0", ribbon && "bottom-[calc(100%/3+var(--line))]")}>
          <Button
            type="button"
            variant="ghost"
            aria-label={`Enlarge ${title} photograph`}
            aria-haspopup="dialog"
            className="size-full cursor-zoom-in touch-pan-y touch-pinch-zoom border-0 p-0 focus-visible:ring-inset"
            {...swipe}
            onClick={() => {
              photos.current?.showModal();
              setEnlarged(true);
            }}
          >
            <Image
              unoptimized
              src={images[index]}
              alt={imageLabel}
              width={800}
              height={800}
              fetchPriority="high"
              className={cn(
                "size-full",
                ribbon || (entry && index === 3) ? "object-cover" : "object-contain",
                ribbon && entry && "object-[50%_60%]",
              )}
            />
            {(!ribbon || entry) && <span className="absolute top-2.5 right-2.5 grid size-11 place-items-center rounded-full bg-white/90 text-black shadow-sm backdrop-blur-md">
              <Maximize aria-hidden="true" />
            </span>}
          </Button>
          {entry && <Button
            type="button"
            aria-haspopup="dialog"
            className={cn(
              "absolute left-3 h-11 gap-1.5 rounded-full bg-[#fffcf6]/95 px-3 text-[13px] font-semibold tracking-tight text-[#1b1916] shadow-lg backdrop-blur-lg hover:bg-white lg:left-4 lg:h-12 lg:gap-2.5 lg:px-5 lg:text-[15px]",
              ribbon ? "top-2.5" : "bottom-3 lg:bottom-4",
            )}
            onClick={(event) => open(event.currentTarget)}
          >
            <Box className="size-5" strokeWidth={1.6} aria-hidden="true" />
            Explore {entry.name} in 3D
          </Button>}
          {!ribbon && <span
            className="pointer-events-none absolute right-3 bottom-5 rounded-full bg-black/70 px-2.5 py-1 text-xs font-medium text-white tabular-nums backdrop-blur-md"
            aria-live="polite"
          >
            {index + 1} / {images.length}
          </span>}
        </div>
        {available && <ProductFilm film={film} title={title} shown={ribbon} obscured={exploring || enlarged} onFailure={hideFilm} />}
      </div>
      <div
        ref={thumbnails}
        role="group"
        aria-label="Product images"
        className="relative mt-2 flex gap-1.5 overflow-x-auto overscroll-x-contain py-0.5 [scrollbar-width:none] lg:gap-3"
      >
        {available && <Button
          type="button"
          variant="ghost"
          aria-label={`Show the ${film.name} film`}
          aria-pressed={ribbon}
          onClick={() => choose(-1)}
          className={cn(
            "relative h-auto min-w-[57px] flex-[1.3] overflow-hidden rounded-lg border-2 border-transparent bg-white p-0 focus-visible:ring-inset md:flex-[1.55]",
            ribbon && "border-foreground",
          )}
        >
          <span className="absolute inset-0.5 grid grid-cols-3 gap-px overflow-hidden rounded-sm">
            <FilmTiles film={film} onFailure={hideFilm} />
          </span>
        </Button>}
        {images.map((url, i) => (
          <Button
            key={url}
            type="button"
            aria-label={`Show image ${i + 1} of ${images.length}`}
            aria-pressed={!ribbon && i === index}
            variant="ghost"
            onClick={() => choose(i)}
            className={cn(
              "aspect-square h-auto min-w-11 flex-1 overflow-hidden rounded-lg border-2 border-transparent bg-muted p-0 focus-visible:ring-inset",
              !ribbon && i === index && "border-foreground",
            )}
          >
            <Image
              unoptimized
              src={url}
              alt=""
              width={160}
              height={160}
              loading="lazy"
              decoding="async"
              fetchPriority="low"
              className={cn("size-full", available ? "object-cover" : "object-contain")}
            />
          </Button>
        ))}
      </div>
      {children}
      {entry?.notice && <p className="mt-2 text-sm text-muted-foreground">{entry.notice}</p>}
      <dialog
        ref={photos}
        onClose={() => setEnlarged(false)}
        aria-label={`${title} photographs`}
        className="fixed inset-0 m-auto max-h-dvh max-w-full bg-background p-0 backdrop:bg-black/80"
        onKeyDown={(event) => {
          if (event.key === "ArrowRight") step(1);
          if (event.key === "ArrowLeft") step(-1);
        }}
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
        <div className="flex items-center justify-center gap-5 p-2">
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
        </div>
      </dialog>
      {exploring && room && <RoomDialog entry={room.entry} listings={room.listings} onClose={() => setExploring(false)} />}
    </section>
  );
}
