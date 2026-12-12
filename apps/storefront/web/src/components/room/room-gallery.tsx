"use client";

import Image from "next/image";
import { Button, cn } from "@f0rge/ui";
import { Box, ChevronLeft, ChevronRight, Maximize, X } from "lucide-react";
import { useEffect, useImperativeHandle, useRef, useState, type ReactNode, type Ref, type TouchEvent } from "react";
import type { Entry, Room } from "./room-data";
import { RoomDialog } from "./room-dialog";

export type RoomLauncher = { open: (button: HTMLButtonElement) => void };

type GalleryProps = {
  ref?: Ref<RoomLauncher>;
  children?: ReactNode;
  title: string;
  entry: Entry;
  listings: Room["listings"];
  images: string[];
  index: number;
  select: (index: number) => void;
};

export function RoomGallery({ ref, children, title, entry, listings, images, index, select }: GalleryProps) {
  const [exploring, setExploring] = useState(false);
  const launcher = useRef<HTMLButtonElement>(null);
  function open(button: HTMLButtonElement) {
    launcher.current = button;
    window.history.pushState({ room: entry.id }, "", "#lounge");
    setExploring(true);
  }
  useImperativeHandle(ref, () => ({ open }));
  useEffect(() => {
    // Back and Forward should follow the same path as the visible controls.
    function restore(event: PopStateEvent) {
      const open = event.state?.room === entry.id && location.hash === "#lounge";
      setExploring(open);
      if (exploring && !open) requestAnimationFrame(() => launcher.current?.focus({ preventScroll: true }));
    }
    window.addEventListener("popstate", restore);
    return () => window.removeEventListener("popstate", restore);
  }, [entry.id, exploring]);
  const photos = useRef<HTMLDialogElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const imageLabel = `${title}, view ${index + 1} of ${images.length}`;
  function step(delta: number) {
    select((index + delta + images.length) % images.length);
  }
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
    <section aria-label="Product photographs" className="min-w-0 self-start lg:sticky lg:top-24">
      <div
        data-main-image
        className="relative aspect-[1.45] overflow-hidden rounded-2xl bg-muted lg:aspect-[1.22]"
      >
        <Button
          type="button"
          variant="ghost"
          aria-label={`Enlarge ${title} photograph`}
          aria-haspopup="dialog"
          className="size-full cursor-zoom-in touch-pan-y touch-pinch-zoom border-0 p-0 focus-visible:ring-inset"
          {...swipe}
          onClick={() => photos.current?.showModal()}
        >
          <Image
            unoptimized
            src={images[index]}
            alt={imageLabel}
            width={800}
            height={800}
            fetchPriority="high"
            className={cn("size-full", index === 3 ? "object-cover" : "object-contain")}
          />
          <span className="absolute top-2.5 right-2.5 grid size-11 place-items-center rounded-full bg-white/90 text-black shadow-sm backdrop-blur-md">
            <Maximize aria-hidden="true" />
          </span>
        </Button>
        <Button
          type="button"
          aria-haspopup="dialog"
          className="absolute bottom-3 left-3 h-11 gap-1.5 rounded-full bg-[#fffcf6]/95 px-3 text-[13px] font-semibold tracking-tight text-[#1b1916] shadow-lg backdrop-blur-lg hover:bg-white lg:bottom-4 lg:left-4 lg:h-12 lg:gap-2.5 lg:px-5 lg:text-[15px]"
          onClick={(event) => open(event.currentTarget)}
        >
          <Box className="size-5" strokeWidth={1.6} aria-hidden="true" />
          Explore {entry.name} in 3D
        </Button>
        <span
          className="pointer-events-none absolute right-3 bottom-5 rounded-full bg-black/70 px-2.5 py-1 text-xs font-medium text-white tabular-nums backdrop-blur-md"
          aria-live="polite"
        >
          {index + 1} / {images.length}
        </span>
      </div>
      <div
        role="group"
        aria-label="Product images"
        className="mt-2 flex gap-1.5 overflow-x-auto py-0.5 lg:gap-3"
      >
        {images.map((url, i) => (
          <Button
            key={url}
            type="button"
            aria-label={`Show image ${i + 1} of ${images.length}`}
            aria-pressed={i === index}
            variant="ghost"
            onClick={() => select(i)}
            className={cn(
              "aspect-square h-auto min-w-11 flex-1 overflow-hidden rounded-lg border-2 border-transparent bg-muted p-0 focus-visible:ring-inset",
              i === index && "border-foreground",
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
              className="size-full object-contain"
            />
          </Button>
        ))}
      </div>
      {children}
      {entry.notice && <p className="mt-2 text-sm text-muted-foreground">{entry.notice}</p>}
      <dialog
        ref={photos}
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
      {exploring && <RoomDialog entry={entry} listings={listings} onClose={() => setExploring(false)} />}
    </section>
  );
}
