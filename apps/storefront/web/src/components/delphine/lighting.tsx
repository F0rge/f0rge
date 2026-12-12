import Image from "next/image";
import { useEffect, useRef, type RefObject } from "react";
import styles from "./flow.module.css";

type Props = {
  still: string;
  alt: string;
  film?: RefObject<HTMLVideoElement | null>;
  showVideo?: boolean;
};

export function Lighting({ still, alt, film, showVideo }: Props) {
  const image = useRef<HTMLImageElement>(null);
  const backdrop = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = backdrop.current!;
    const photo = image.current!;
    const video = film?.current;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    // Stretch just the outer pixels into the gutters. This small, soft
    // backdrop follows the lighting as the camera changes angle.
    function draw() {
      if (!ctx) return;
      const source = showVideo && video && video.readyState >= 2 ? video : photo;
      if (!photo.naturalWidth && source === photo) return;
      const w = source === photo ? photo.naturalWidth : video!.videoWidth;
      const h = source === photo ? photo.naturalHeight : video!.videoHeight;
      for (const [sx, sw, dx] of [[0, 1, 0], [0, w, 80], [w - 1, 1, 160]]) {
        ctx.drawImage(source, sx, 0, sw, 1, dx, 0, 80, 80);
        ctx.drawImage(source, sx, 0, sw, h, dx, 80, 80, 80);
        ctx.drawImage(source, sx, h - 1, sw, 1, dx, 160, 80, 80);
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
  }, [showVideo, still, film]);
  return <>
    <canvas ref={backdrop} aria-hidden width={240} height={240} className={styles.backdrop} />
    <Image ref={image} unoptimized draggable={false} src={still} alt={alt} fill />
  </>;
}
