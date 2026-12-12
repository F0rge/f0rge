"use client";

import { Button, useMediaQuery } from "@f0rge/ui";
import { ArrowUpRight, Maximize, Pause, Play, Volume2, VolumeX, X } from "lucide-react";
import Image from "next/image";
import Link from "next/link";
import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { filmChapter, homepageFilm } from "./homepage-film";
import type { FeaturedPiece } from "./homepage-hero";
import { useFilmPlayback } from "./use-film-playback";
import styles from "./homepage-ribbon.module.css";

function number(value: number) {
  return String(value).padStart(2, "0");
}

type Chapters = NonNullable<ReturnType<typeof homepageFilm>>;

function Ribbon({ chapters, onFailure }: { chapters: Chapters; onFailure: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const expand = useRef<HTMLButtonElement>(null);
  const currentPanel = useRef<HTMLButtonElement>(null);
  const shop = useRef<HTMLAnchorElement>(null);
  const desktop = useMediaQuery("(min-width: 721px)");
  const [full, setFull] = useState(false);
  const { band, video, shot, previous, paused, muted, setMuted, toggle, sound, seek } = useFilmPlayback({
    src: "/films/afterlight.mp4",
    mobileSrc: "/films/afterlight-mobile.mp4",
    active: true,
    full,
    shotAt: filmChapter,
  });
  const piece = chapters[shot];

  useLayoutEffect(() => {
    if (full) dialog.current!.showModal();
  }, [full]);

  useLayoutEffect(() => {
    // On desktop the film covers the selected button. Keep keyboard focus visible.
    if (desktop && currentPanel.current === document.activeElement) shop.current?.focus({ preventScroll: true });
  }, [desktop, shot]);

  const caption = <div className={styles.caption}>
    <span>In focus &nbsp; {number(shot + 1)} / {number(chapters.length)}</span>
    <Link ref={full ? undefined : shop} href={piece.href} prefetch={false}>{piece.name}<ArrowUpRight aria-hidden="true" /></Link>
  </div>;
  const playback = <>
    <Button type="button" aria-label={paused ? "Play film" : "Pause film"} onClick={toggle}>
      {paused ? <Play /> : <Pause />}
    </Button>
    <Button type="button" aria-label={muted ? "Unmute film" : "Mute film"} onClick={sound}>
      {muted ? <VolumeX /> : <Volume2 />}
    </Button>
  </>;

  return <section ref={band} aria-label="Featured furniture film" data-glass-dark data-slide={Math.abs(shot - previous) === 1}
    className={styles.ribbon} style={{ "--chapter": shot } as CSSProperties}>
    <div className={styles.screen}>
      {/* Like ProductFilm, keep a single media element in place when opening full view. */}
      <dialog ref={dialog} className={styles.viewer} aria-label="Featured furniture film full view" aria-hidden={!full}
        onClose={() => {
          setFull(false);
          expand.current?.focus({ preventScroll: true });
        }}>
        <video ref={video} muted={muted} loop playsInline disablePictureInPicture preload="none"
          poster="/films/afterlight.webp" aria-label="Afterlight, furniture close-ups with instrumental music"
          onVolumeChange={(event) => setMuted(event.currentTarget.muted)} onError={onFailure} />
        {full && <>
          <div className={styles.controls}>
            {playback}
            <Button type="button" aria-label="Close full view" onClick={() => dialog.current?.close()}><X /></Button>
          </div>
          {caption}
        </>}
      </dialog>
      <div className={styles.controls}>
        {playback}
        <Button type="button" ref={expand} aria-label="Open full view" aria-haspopup="dialog" onClick={() => setFull(true)}>
          <Maximize />
        </Button>
      </div>
      {caption}
    </div>

    {chapters.map(({ sku, name, room, start }, index) => (
      <Button key={sku} type="button" className={styles.panel} aria-pressed={shot === index}
        ref={shot === index ? currentPanel : undefined} tabIndex={desktop && shot === index ? -1 : 0}
        aria-label={`Show ${name}, ${number(index + 1)}`} onClick={() => seek(start + (paused ? .65 : .02))}>
        {/* The tall crop displays the full height of a room photo up to 3:2 wide. */}
        <Image src={room.src} alt="" fill sizes="(max-width: 720px) 23vw, clamp(416px, min(49vw, 80svh), 819px)"
          style={{ objectPosition: room.position }}
          onError={event => { event.currentTarget.hidden = true; }} />
        <span aria-hidden="true">{number(index + 1)}</span>
      </Button>
    ))}
    <noscript><style>{`.${styles.ribbon}{display:none}`}</style></noscript>
  </section>;
}

export function HomepageRibbon({ pieces }: { pieces: FeaturedPiece[] }) {
  const [failed, setFailed] = useState(false);
  const chapters = homepageFilm(pieces);
  return chapters && !failed ? <Ribbon chapters={chapters} onFailure={() => setFailed(true)} /> : null;
}
