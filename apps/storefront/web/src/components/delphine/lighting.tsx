import Image from "next/image";
import { useEffect, useRef, type RefObject } from "react";
import styles from "./flow.module.css";

type Props = {
  still: string;
  alt: string;
  film?: RefObject<HTMLVideoElement | null>;
  showVideo?: boolean;
  backdrop?: RefObject<HTMLCanvasElement | null>;
  photo?: RefObject<HTMLImageElement | null>;
  onReady?: () => void;
  scrub?: RefObject<HTMLCanvasElement | null>;
};

// Stretch just the outer pixels into the gutters so the lighting follows
// the camera. During scrubbing use the exact frame already on the canvas.
export function light(canvas: HTMLCanvasElement, source: CanvasImageSource, w: number, h: number) {
  const ctx = canvas.getContext("2d");
  if (!ctx || !w || !h) return;
  for (const [sx, sw, dx] of [[0, 1, 0], [0, w, 80], [w - 1, 1, 160]]) {
    ctx.drawImage(source, sx, 0, sw, 1, dx, 0, 80, 80);
    ctx.drawImage(source, sx, 0, sw, h, dx, 80, 80, 80);
    ctx.drawImage(source, sx, h - 1, sw, 1, dx, 160, 80, 80);
  }
}

export function Lighting({ still, alt, film, showVideo, backdrop, scrub, photo: supplied, onReady }: Props) {
  const fallback = useRef<HTMLImageElement>(null);
  const image = supplied ?? fallback;
  const internal = useRef<HTMLCanvasElement>(null);
  const background = backdrop ?? internal;
  // A fast A → B → A reversal can finish before B loads. Next Image deduplicates
  // its onLoad by the last completed URL, so observe the actual image instead.
  useEffect(() => {
    if (!onReady) return;
    const element = image.current!;
    element.addEventListener("load", onReady);
    if (element.complete && element.naturalWidth) onReady();
    return () => element.removeEventListener("load", onReady);
  }, [image, still, onReady]);
  useEffect(() => {
    const canvas = background.current!;
    const photo = image.current!;
    const video = film?.current;
    function draw() {
      if (showVideo && video && video.readyState >= 2) {
        light(canvas, video, video.videoWidth, video.videoHeight);
      } else if (!scrub?.current || scrub.current.hidden) {
        light(canvas, photo, photo.naturalWidth, photo.naturalHeight);
      }
    }
    draw();
    photo.addEventListener("load", draw);
    let frame = 0;
    if (showVideo && video?.requestVideoFrameCallback) {
      const paint = () => { draw(); frame = video.requestVideoFrameCallback(paint); };
      frame = video.requestVideoFrameCallback(paint);
    }
    return () => {
      photo.removeEventListener("load", draw);
      if (frame) video?.cancelVideoFrameCallback(frame);
    };
  }, [showVideo, still, film, background, scrub, image]);
  return <>
    <canvas ref={background} aria-hidden width={240} height={240} className={styles.backdrop} />
    <Image ref={image} unoptimized draggable={false} src={still} alt={alt} fill />
  </>;
}
