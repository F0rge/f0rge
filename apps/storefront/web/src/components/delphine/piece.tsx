import { Button } from "@f0rge/ui";
import { ArrowDown, Play, Plus, ZoomIn } from "lucide-react";
import { light, Lighting } from "./lighting";
import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type PointerEvent, type Ref } from "react";
import { width, type ScrubFrames } from "./scrub";
import styles from "./flow.module.css";

export type PieceHandle = {
  index: number;
  scrub: (value: number, neighbour: number) => void;
};

function phaseAt(value: number) {
  return value === 0 || value === 1 ? value : value < .5 ? .25 : .75;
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
  const joinTime = sheets * 12 / 60;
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
  const missing = useRef(false);

  // Once an exact HD endpoint is ready it can replace the last drawn tile.
  // Never unveil a previous src or an incomplete image during a handoff.
  const reveal = useCallback(() => {
    const value = pose.current;
    const image = photo.current;
    if ((!missing.current && value !== 0 && value !== 1) || !image?.complete || !image.naturalWidth) return;
    if (!image.currentSrc.endsWith(base + (value >= .5 ? "-joined.webp" : ".webp"))) return;
    frames.cancel();
    surface.current!.hidden = true;
    light(backdrop.current!, image, image.naturalWidth, image.naturalHeight);
  }, [base, frames]);

  const paint = useCallback((image: ImageBitmap | null, frame: number, second?: ImageBitmap) => {
    const canvas = surface.current;
    const ctx = canvas?.getContext("2d", { alpha: false });
    if (!canvas || !ctx || !backdrop.current) return;
    missing.current = !image;
    if (!image) return reveal();
    if (!canvas.hidden && Number(canvas.dataset.frame) === frame) return;
    const put = (sheet: ImageBitmap, n: number) => {
      const x = n % 4 * width;
      const y = Math.floor(n % 12 / 4) * height;
      ctx.drawImage(sheet, x, y, width, height, 0, 0, width, height);
    };
    const n = Math.floor(frame);
    put(image, n);
    // Blend consecutive real poses for small wheel steps on fast displays.
    if (second && frame > n) {
      ctx.globalAlpha = frame - n;
      put(second, n + 1);
      ctx.globalAlpha = 1;
    }
    light(backdrop.current, canvas, width, height);
    canvas.dataset.frame = String(frame);
    canvas.hidden = false;
  }, [height, reveal]);

  const draw = useCallback((value: number, near: number) => {
    if (!active || reduced) return;
    missing.current = false;
    frames.request(index, value, near, paint);
    if (value === 0 || value === 1) reveal();
  }, [active, reduced, frames, index, paint, reveal]);

  const scrub = useCallback((value: number, near: number) => {
    const video = film.current;
    attempt.current++;
    if (video && !video.paused) video.pause();
    const previous = pose.current;
    pose.current = value;
    if (phaseAt(previous) !== phaseAt(value)) {
      setMoving(false);
      setPhase(phaseAt(value));
    }
    draw(value, near);
  }, [draw]);

  useImperativeHandle(ref, () => ({ index, scrub }), [index, scrub]);
  useLayoutEffect(() => {
    if (!active || reduced) return;
    const canvas = surface.current!;
    const image = photo.current!;
    if (frames.restore(canvas)) light(backdrop.current!, canvas, width, height);
    return () => frames.remember(canvas, image);
  }, [active, reduced, frames, height]);
  useLayoutEffect(() => {
    draw(joined, neighbour);
    return () => frames.cancel();
  }, [joined, neighbour, draw, frames]);

  useEffect(() => {
    const video = film.current;
    if (!animate || !video || !moving || !assembled) return;
    let frame = 0;
    function stopAtJoin() {
      if (!video) return;
      if (film.current !== video || video.paused || video.currentTime >= joinTime) {
        video.pause();
        setMoving(false);
      } else {
        frame = requestAnimationFrame(stopAtJoin);
      }
    }
    frame = requestAnimationFrame(stopAtJoin);
    return () => cancelAnimationFrame(frame);
  }, [animate, moving, assembled, joinTime]);

  function move(close: boolean) {
    const video = film.current;
    const id = ++attempt.current;
    frames.cancel();
    surface.current!.hidden = true;
    const start = pose.current;
    pose.current = close ? 1 : 0;
    setPhase(pose.current);
    // Before the clip can play, go straight to the requested still. Delayed
    // metadata must never undo a selection or start playback unexpectedly.
    if (!video || video.readyState < 2) {
      video?.pause();
      setMoving(false);
      return;
    }
    video.currentTime = close ? start * joinTime : returnTime + (1 - start) * joinTime;
    setMoving(true);
    video.play().catch(() => {
      if (attempt.current === id) setMoving(false);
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
          {animate && <video ref={film} src={base + ".mp4"} muted playsInline preload="auto" aria-hidden="true"
            className={showVideo ? styles.visible : styles.hidden}
            onEnded={() => setMoving(false)}
            onPause={() => setMoving(false)}
            onError={() => { setFailed(true); setMoving(false); }} />}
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
