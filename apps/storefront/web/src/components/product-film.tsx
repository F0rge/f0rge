"use client";

import { Button, cn } from "@f0rge/ui";
import { Expand, Maximize, Minimize, Pause, Play, Shrink, Volume2, VolumeX, X } from "lucide-react";
import Image from "next/image";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { filmShot, type Film } from "./product-films";
import styles from "./product-film.module.css";

type Props = {
  film: Film;
  title: string;
  shown: boolean;
  obscured: boolean;
  onFailure: () => void;
};

export function FilmTiles({ film, onFailure }: Pick<Props, "film" | "onFailure">) {
  return film.tiles.map((src) => (
    <Image key={src} src={src} unoptimized alt="" width={640} height={360} draggable={false}
      className="size-full min-w-0 object-cover" onError={onFailure} />
  ));
}

function useFilmPlayback(src: string, active: boolean, full: boolean) {
  const band = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [visible, setVisible] = useState(false);
  const [paused, setPaused] = useState<boolean | null>(null);
  const [muted, setMuted] = useState(true);
  const [shot, setShot] = useState(0);

  useEffect(() => {
    const preference = window.matchMedia("(prefers-reduced-motion: reduce)");
    const followPreference = () => setPaused(preference.matches);
    followPreference();
    preference.addEventListener("change", followPreference);
    return () => preference.removeEventListener("change", followPreference);
  }, []);

  useEffect(() => {
    let inView = false;
    const sync = () => setVisible((inView || full) && !document.hidden);
    const hide = () => setVisible(false);
    const observer = new IntersectionObserver((entries) => {
      inView = entries[entries.length - 1].isIntersecting;
      sync();
    });
    observer.observe(band.current!);
    document.addEventListener("visibilitychange", sync);
    window.addEventListener("pagehide", hide);
    window.addEventListener("pageshow", sync);
    return () => {
      observer.disconnect();
      document.removeEventListener("visibilitychange", sync);
      window.removeEventListener("pagehide", hide);
      window.removeEventListener("pageshow", sync);
    };
  }, [full]);

  useEffect(() => {
    const player = video.current!;
    if (!active || !visible) player.muted = true;
    if (!active || !visible || paused !== false) {
      player.pause();
      return;
    }
    // Leave the MP4 untouched until the strip can actually play.
    if (!player.src) player.src = src;
    player.play().catch((error) => {
      if (error.name === "AbortError") return;
      player.muted = true;
      setPaused(true);
    });
    if (!player.requestVideoFrameCallback) {
      const update = () => setShot(filmShot(player.currentTime));
      player.addEventListener("timeupdate", update);
      return () => player.removeEventListener("timeupdate", update);
    }

    function paint(_: number, { mediaTime }: VideoFrameCallbackMetadata) {
      setShot(filmShot(mediaTime));
      frame = player.requestVideoFrameCallback(paint);
    }
    let frame = player.requestVideoFrameCallback(paint);
    return () => player.cancelVideoFrameCallback(frame);
  }, [active, visible, paused, src]);

  function sound() {
    const player = video.current!;
    player.muted = !player.muted;
    if (!player.muted) setPaused(false);
  }

  return { band, video, shot, muted, setMuted, paused, sound, toggle: () => setPaused(!paused) };
}

export function ProductFilm({ film, title, shown, obscured, onFailure }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const expand = useRef<HTMLButtonElement>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const [full, setFull] = useState(false);
  const [fill, setFill] = useState(false);
  const [fullscreen, setFullscreen] = useState<"enter" | "exit" | null>(null);
  const playback = useFilmPlayback(film.src, shown && !obscured, full);
  const { band, video, shot, muted, paused, sound, toggle } = playback;
  const slot = shot < 2 ? 0 : shot < 5 ? 1 : 2;
  const Audio = muted ? VolumeX : Volume2;
  const Motion = paused ? Play : Pause;
  const audioLabel = muted ? "Unmute film" : "Mute film";
  const motionLabel = paused ? "Resume motion" : "Pause motion";
  const fitLabel = fill ? "Fit video" : "Fill screen";

  useLayoutEffect(() => {
    if (full) dialog.current!.showModal();
  }, [full]);

  useEffect(() => {
    if (!full || !document.fullscreenEnabled || document.fullscreenElement) return;
    function sync() {
      setFullscreen(document.fullscreenElement ? "exit" : "enter");
    }
    sync();
    document.addEventListener("fullscreenchange", sync);
    return () => {
      document.removeEventListener("fullscreenchange", sync);
      if (document.fullscreenElement === document.documentElement) void document.exitFullscreen().catch(() => {});
    };
  }, [full]);

  return (
    <div ref={band} hidden={!shown} className={styles.band} data-slot={slot} role="group"
      aria-label={`${title} detail film with instrumental music`}
      style={{ "--tone": film.tint, "--focus": `${film.focus[shot]}%` } as CSSProperties}>
      <div className={styles.tiles}><FilmTiles film={film} onFailure={onFailure} /></div>

      {/* The same media element stays mounted when the browser promotes its window
          to a modal, keeping playback time, audio and the buffered 1440p source. */}
      <dialog ref={dialog} className={styles.viewer} aria-label={`${title} full view`} aria-hidden={!full}
        onClose={() => {
          setFull(false);
          setFullscreen(null);
          expand.current?.focus({ preventScroll: true });
        }}>
        <video ref={video} muted={muted} loop playsInline preload="none" disablePictureInPicture
          aria-label={`${title} close-ups with instrumental music`} poster={film.tiles[full ? film.poster : 0]}
          className={cn("size-full", fill && styles.fill)}
          onError={onFailure}
          onVolumeChange={(event) => playback.setMuted(event.currentTarget.muted)}
          onTouchStart={({ touches }) => {
            start.current = touches.length === 1 ? { x: touches[0].clientX, y: touches[0].clientY } : null;
          }}
          onTouchEnd={({ changedTouches }) => {
            const touch = changedTouches[0];
            if (start.current && touch.clientY - start.current.y > 75 && Math.abs(touch.clientX - start.current.x) < 50) {
              dialog.current?.close();
            }
            start.current = null;
          }}
        />
        {full && <>
          <div className={styles.head}>
            <div className="flex items-baseline gap-3 portrait:grid portrait:gap-1">
              <strong className="font-serif text-4xl leading-none font-normal portrait:text-[clamp(42px,11vw,72px)]">{film.name}</strong>
              <span className="text-sm text-white/80">{title.replace(film.name, "").trim()}</span>
            </div>
            <Button type="button" aria-label="Close full view" onClick={() => dialog.current?.close()}>
              <span><X /></span>
            </Button>
          </div>
          <div className={styles.foot}>
            <Button type="button" aria-label={audioLabel} onClick={sound}>
              <span><Audio />{audioLabel}</span>
            </Button>
            <Button type="button" aria-label={motionLabel} className={styles.motion} onClick={toggle}>
              <span><Motion /></span>
            </Button>
            <Button type="button" aria-label={fitLabel} className={styles.fit} onClick={() => setFill(!fill)}>
              <span>{fill ? <Shrink /> : <Expand />}{fitLabel}</span>
            </Button>
            {fullscreen && <Button type="button" className={styles.native}
              aria-label={fullscreen === "exit" ? "Exit fullscreen" : "Enter fullscreen"}
              onClick={() => {
                const change = document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen();
                void change.catch(() => setFullscreen(null));
              }}>
              <span>{fullscreen === "exit" ? <Minimize /> : <Maximize />}</span>
            </Button>}
          </div>
        </>}
      </dialog>

      <Button type="button" aria-label={audioLabel} className={styles.sound} onClick={sound}>
        <span><Audio /></span>
      </Button>
      <Button type="button" aria-label={motionLabel} className={cn(styles.pause, !paused && styles.playing)} onClick={toggle}>
        <span><Motion /></span>
      </Button>
      <Button ref={expand} type="button" aria-label="Open full view" aria-haspopup="dialog" className={styles.expand}
        onClick={() => {
          setFill(false);
          setFull(true);
        }}>
        <span><Maximize /><span>Full view</span></span>
      </Button>
    </div>
  );
}
