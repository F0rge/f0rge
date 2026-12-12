"use client";

import { useCallback, useEffect, useRef, useState } from "react";

interface Playback {
  src: string;
  mobileSrc?: string;
  active: boolean;
  full: boolean;
  shotAt: (seconds: number) => number;
}

function saveData() {
  return (navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;
}

export function useFilmPlayback({ src, mobileSrc, active, full, shotAt }: Playback) {
  const band = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [visible, setVisible] = useState(false);
  const [paused, setPaused] = useState<boolean | null>(null);
  const [muted, setMuted] = useState(true);
  const [{ shot, previous }, setPosition] = useState({ shot: 0, previous: 0 });
  const setShot = useCallback((next: number) => {
    setPosition(current => next === current.shot ? current : { shot: next, previous: current.shot });
  }, []);

  useEffect(() => {
    const preference = window.matchMedia("(prefers-reduced-motion: reduce)");
    const followPreference = () => setPaused(preference.matches || Boolean(mobileSrc && saveData()));
    followPreference();
    preference.addEventListener("change", followPreference);
    return () => preference.removeEventListener("change", followPreference);
  }, [mobileSrc]);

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

  // Pick once on first use. Rotation and full view keep the same buffered film.
  const load = useCallback(() => {
    const player = video.current!;
    if (!player.src) {
      player.src = mobileSrc && (saveData() || window.matchMedia("(max-width: 720px)").matches) ? mobileSrc : src;
    }
    return player;
  }, [src, mobileSrc]);

  useEffect(() => {
    const player = video.current!;
    if (!active || !visible) player.muted = true;
    if (!active || !visible || paused !== false) {
      player.pause();
      return;
    }
    // Leave the MP4 untouched until the strip can actually play.
    load();
    player.play().catch((error) => {
      if (error.name === "AbortError") return;
      player.muted = true;
      setPaused(true);
    });
    if (!player.requestVideoFrameCallback) {
      const update = () => setShot(shotAt(player.currentTime));
      player.addEventListener("timeupdate", update);
      return () => player.removeEventListener("timeupdate", update);
    }

    function paint(_: number, { mediaTime }: VideoFrameCallbackMetadata) {
      if (!player.seeking) setShot(shotAt(mediaTime));
      frame = player.requestVideoFrameCallback(paint);
    }
    let frame = player.requestVideoFrameCallback(paint);
    return () => player.cancelVideoFrameCallback(frame);
  }, [active, visible, paused, load, shotAt, setShot]);

  useEffect(() => {
    const player = video.current!;
    // Keep the caption on the displayed frame until the selected chapter is ready.
    // Paused films don't run the frame callback.
    const update = () => setShot(shotAt(player.currentTime));
    player.addEventListener("seeked", update);
    return () => player.removeEventListener("seeked", update);
  }, [shotAt, setShot]);

  function seek(seconds: number) {
    // A paused viewer may choose a chapter before the first media request.
    const player = load();
    player.preload = "auto";
    const jump = () => {
      player.onloadedmetadata = null;
      player.currentTime = seconds;
    };
    if (player.readyState === 0) player.onloadedmetadata = jump;
    else jump();
  }

  function sound() {
    const player = video.current!;
    player.muted = !player.muted;
    if (!player.muted) setPaused(false);
  }

  return { band, video, shot, previous, muted, setMuted, paused, sound, seek, toggle: () => setPaused(!paused) };
}
