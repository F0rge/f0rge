import { Button } from "@f0rge/ui";
import { ArrowDown, Play, Plus, ZoomIn } from "lucide-react";
import { light, Lighting } from "./lighting";
import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type PointerEvent, type Ref } from "react";
import { perPack, width, type ScrubFrames } from "./scrub";
import styles from "./flow.module.css";

export type PieceHandle = {
  index: number;
  scrub: (value: number, neighbour: number) => void;
};

function phaseAt(value: number) {
  return value === 0 || value === 1 ? value : value < .5 ? .25 : .75;
}

function snapshot(canvas: HTMLCanvasElement, source: HTMLVideoElement | HTMLImageElement) {
  const ctx = canvas.getContext("2d", { alpha: false });
  if (!ctx) return;
  ctx.drawImage(source, 0, 0, canvas.width, canvas.height);
  delete canvas.dataset.frame;
  canvas.hidden = false;
}

// A video that is seeking may still show an earlier pose.
function hold(canvas: HTMLCanvasElement, video: HTMLVideoElement, photo?: HTMLImageElement) {
  if (!video.paused && !video.seeking && video.readyState >= 2) snapshot(canvas, video);
  else if (canvas.hidden && photo?.complete && photo.naturalWidth) snapshot(canvas, photo);
}

type Props = {
  ref: Ref<PieceHandle>;
  frames: ScrubFrames;
  neighbour: number;
  index: number;
  joined: number;
  active: boolean;
  reduced: boolean;
  next: () => void;
  enlarge: (src: string) => void;
};

export function Piece({ ref, frames, index, joined, neighbour, active, reduced, next, enlarge }: Props) {
  const { name, sections, media, height, sheets } = frames.product;
  // Each silent film plays to the joined pose and back, with both endpoint
  // frames included. Only the Assemble / Separate buttons seek through it.
  const joinTime = sheets * perPack / 60;
  const returnTime = joinTime + 1 / 60;
  const part = sections[index];
  const base = media + "/" + part.id;
  const [detail, setDetail] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const pose = useRef(joined);
  // Only React-render when the controls or still image need to change.
  const [phase, setPhase] = useState(phaseAt(joined));
  const surface = useRef<HTMLCanvasElement>(null);
  const backdrop = useRef<HTMLCanvasElement>(null);
  const photo = useRef<HTMLImageElement>(null);
  const [moving, setMoving] = useState(false);
  const film = useRef<HTMLVideoElement>(null);
  const drag = useRef<{ x: number; y: number; start: number; width: number } | null>(null);
  const assembled = phase >= 0.5;
  const still = base + (assembled ? "-joined.webp" : ".webp");
  const animate = active && !reduced && !failed;

  const attempt = useRef(0);
  const playback = useRef<"idle" | "starting" | "playing">("idle");
  const missing = useRef(false);

  // Once an exact HD endpoint is ready it can replace the last drawn pose.
  // Never unveil a previous src or an incomplete image during a handoff.
  const reveal = useCallback(() => {
    const value = pose.current;
    const image = photo.current;
    if (playback.current === "starting" || (!missing.current && value !== 0 && value !== 1) || !image?.complete || !image.naturalWidth) return;
    if (!image.currentSrc.endsWith(base + (value >= .5 ? "-joined.webp" : ".webp"))) return;
    frames.cancel();
    surface.current!.hidden = true;
    light(backdrop.current!, image, image.naturalWidth, image.naturalHeight);
    return true;
  }, [base, frames]);

  const paint = useCallback((image: ImageBitmap | null, frame: number) => {
    const canvas = surface.current;
    const ctx = canvas?.getContext("2d", { alpha: false });
    if (!canvas || !ctx || !backdrop.current) return;
    // A single missing pack should never flick back to the endpoint between
    // valid poses. Keep the last frame from this section until another arrives.
    if (!image && !canvas.hidden && canvas.dataset.frame !== undefined &&
        pose.current !== 0 && pose.current !== 1) return;
    missing.current = !image;
    if (!image) return reveal();
    if (!canvas.hidden && Number(canvas.dataset.frame) === frame) return;
    // Each frame is already at canvas resolution. Cross-fading would double
    // outlines and seams on parts that move between adjacent poses.
    ctx.drawImage(image, 0, 0);
    light(backdrop.current, image, width, height);
    canvas.dataset.frame = String(frame);
    canvas.hidden = false;
  }, [height, reveal]);

  const draw = useCallback((value: number, near: number) => {
    if (!active || reduced) return;
    missing.current = false;
    const opening = frames.request(index, value, near, paint);
    if (value === 0 || value === 1) reveal();
    return opening;
  }, [active, reduced, frames, index, paint, reveal]);

  const scrub = useCallback((value: number, near: number) => {
    const video = film.current;
    attempt.current++;
    if (playback.current !== "idle") setMoving(false);
    playback.current = "idle";
    if (video && !video.paused) {
      hold(surface.current!, video);
      video.pause();
    }
    const previous = pose.current;
    pose.current = value;
    if (phaseAt(previous) !== phaseAt(value)) {
      setPhase(phaseAt(value));
    }
    draw(value, near);
  }, [draw]);

  useImperativeHandle(ref, () => ({ index, scrub }), [index, scrub]);
  useLayoutEffect(() => {
    if (!active || reduced) return;
    const canvas = surface.current!;
    const image = photo.current!;
    const video = film.current;
    if (frames.restore(canvas)) light(backdrop.current!, canvas, width, height);
    return () => {
      if (video) hold(canvas, video);
      frames.remember(canvas, image);
    };
  }, [active, reduced, frames, height]);
  useLayoutEffect(() => {
    const clip = film.current;
    // Some browsers download the entire file even with preload="metadata".
    // Let the first scroll frames load before warming up the button.
    void draw(joined, neighbour)?.then(() => {
      if (clip && film.current === clip) clip.preload = "metadata";
    });
    return () => frames.cancel();
  }, [joined, neighbour, draw, frames]);

  const showStill = useCallback(() => {
    const video = film.current;
    const played = playback.current === "playing";
    playback.current = "idle";
    setMoving(false);
    if (reveal() || !surface.current || !backdrop.current) return;
    // The target photo may be slow or missing. Capture the finished film
    // before hiding it, or use its exact scrub pose if playback was denied.
    if (played && video && video.readyState >= 2 && !video.seeking) {
      snapshot(surface.current, video);
      light(backdrop.current, surface.current, width, height);
    } else {
      draw(pose.current, index);
    }
  }, [draw, height, index, reveal]);

  useEffect(() => {
    const video = film.current;
    if (!animate || !video || !moving || !assembled) return;
    let frame = 0;
    function stopAtJoin() {
      if (!video || film.current !== video || playback.current !== "playing") return;
      if (video.paused || video.currentTime >= joinTime) {
        showStill();
        video.pause();
      } else {
        frame = requestAnimationFrame(stopAtJoin);
      }
    }
    frame = requestAnimationFrame(stopAtJoin);
    return () => cancelAnimationFrame(frame);
  }, [animate, moving, assembled, joinTime, showStill]);

  function showClip() {
    const video = film.current;
    if (playback.current !== "starting" || !video || video.paused || video.seeking || video.readyState < 2) return;
    playback.current = "playing";
    setMoving(true);
  }

  function stopped() {
    if (film.current?.paused && playback.current !== "idle") showStill();
  }

  function move(close: boolean) {
    const video = film.current;
    const id = ++attempt.current;
    frames.cancel();
    const start = video && !video.paused
      ? Math.max(0, Math.min(1, video.currentTime / joinTime, 1 + (returnTime - video.currentTime) / joinTime))
      : pose.current;
    pose.current = close ? 1 : 0;
    setPhase(pose.current);
    // Metadata alone is enough to seek. If even that hasn't arrived, go
    // straight to the still and never start playback on a delayed load.
    if (!video || video.readyState < 1) {
      if (video) {
        video.pause();
        video.preload = "metadata";
      }
      return showStill();
    }
    hold(surface.current!, video, photo.current!);
    playback.current = "starting";
    setMoving(false);
    video.currentTime = close ? start * joinTime : returnTime + (1 - start) * joinTime;
    video.play().catch(() => {
      if (attempt.current === id) showStill();
    });
  }

  function select(i: number) {
    setDetail(i === detail ? null : i);
    if (pose.current > 0) move(false);
  }

  function slide(event: PointerEvent<HTMLDivElement>) {
    const start = drag.current;
    if (!start || !active || reduced) return;
    const dx = event.clientX - start.x;
    if (Math.abs(dx) < 4 || Math.abs(dx) < Math.abs(event.clientY - start.y)) return;
    scrub(Math.max(0, Math.min(1, start.start - dx / start.width)), index);
  }

  const showVideo = animate && moving;
  return (
    <div className={styles.scene}>
      <div className={styles.stage}>
        <div className={styles.art}
          onPointerDown={(event) => {
            if (!event.isPrimary || event.button !== 0 || (event.target as Element).closest("button")) return;
            drag.current = { x: event.clientX, y: event.clientY, start: pose.current, width: event.currentTarget.clientWidth * .65 };
            event.currentTarget.setPointerCapture(event.pointerId);
          }}
          onPointerMove={slide}
          onLostPointerCapture={() => { drag.current = null; }}
        >
          <Lighting film={film} showVideo={showVideo} still={still} backdrop={backdrop} scrub={surface} photo={photo} onReady={reveal}
            alt={part.title + (assembled ? ", assembled" : ", exploded view")} />
          <canvas ref={surface} hidden aria-hidden className={styles.scrub} width={width} height={height} />
          {animate && <video ref={film} src={base + ".mp4"} muted playsInline preload="none" aria-hidden="true"
            className={showVideo ? styles.visible : styles.hidden}
            onPlaying={showClip}
            onSeeked={showClip}
            onEnded={stopped}
            onPause={stopped}
            onError={() => { setFailed(true); if (playback.current !== "idle") showStill(); }} />}
          {!moving && phase === 0 && part.details.map(({ x, y, name }, i) => (
            <Button className={styles.pin} key={name} style={{ left: x + "%", top: y + "%" }}
              aria-pressed={detail === i} aria-label={"Show " + name} onClick={() => select(i)}>
              <Plus aria-hidden />
            </Button>
          ))}
        </div>
        <Button className={styles.zoom} aria-label={"Enlarge " + part.title.toLowerCase()}
          aria-haspopup="dialog" onClick={() => enlarge(still)}><ZoomIn aria-hidden /></Button>
        <div className={styles.actions}>
          <Button variant="ghost" aria-label={(assembled ? "Separate" : "Assemble") + " this section"}
            onClick={() => move(!assembled)}>
            <Play aria-hidden size={14} fill="currentColor" />{assembled ? "Separate" : "Assemble"}
          </Button>
          <Button variant="ghost" onClick={next} aria-label={index === sections.length - 1 ? "See the finale" : "Scroll to explore the next section"}>
            <ArrowDown aria-hidden /><span>{index === sections.length - 1 ? "See the finale" : "Scroll to explore"}</span>
          </Button>
        </div>
      </div>
      <div className={styles.copy}>
        <div className={styles.caption}><span>0{index + 1} / 0{sections.length + 1}</span>Inside {name}</div>
        <h2 aria-live="polite">{part.title}</h2>
        <div className={styles.details}>
          {part.details.map(({ name }, i) => (
            <Button variant="ghost" key={name} aria-pressed={detail === i} onClick={() => select(i)}>{name}</Button>
          ))}
        </div>
        <p aria-live="polite">{detail === null ? part.copy : part.details[detail].copy}</p>
      </div>
    </div>
  );
}
