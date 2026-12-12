import { Button } from "@f0rge/ui";
import { ArrowDown, Play, Plus, ZoomIn } from "lucide-react";
import { Lighting } from "./lighting";
import { useEffect, useRef, useState, type PointerEvent } from "react";
import { media, sections } from "./sections";
import styles from "./flow.module.css";

// Each silent film runs from the exploded view to the joined piece and back.
// Both directions play natively. Only scrolling and dragging need to seek.
const joinTime = 72 / 60;
const returnTime = 73 / 60;

type Props = {
  index: number;
  joined: number;
  active: boolean;
  reduced: boolean;
  next: () => void;
  enlarge: (src: string) => void;
};

export function Piece({ index, joined, active, reduced, next, enlarge }: Props) {
  const part = sections[index];
  const base = media + "/" + part.id;
  const [detail, setDetail] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const [pose, setPose] = useState(joined);
  const [moving, setMoving] = useState(false);
  const film = useRef<HTMLVideoElement>(null);
  const drag = useRef<{ x: number; start: number } | null>(null);
  const assembled = pose >= 0.5;
  const still = base + (assembled ? "-joined.webp" : ".webp");
  const animate = active && !reduced && !failed;

  const attempt = useRef(0);

  useEffect(() => {
    const video = film.current;
    const frame = requestAnimationFrame(() => {
      if (!video) return;
      attempt.current++;
      video.pause();
      setMoving(false);
      setPose(joined);
      if (video.readyState >= 1 && joined > 0 && joined < 1) video.currentTime = joinTime * joined;
    });
    return () => cancelAnimationFrame(frame);
  }, [joined, animate]);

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
  }, [animate, moving, assembled]);

  function move(close: boolean) {
    const video = film.current;
    const id = ++attempt.current;
    setPose(close ? 1 : 0);
    // Before the clip can play, go straight to the requested still. Delayed
    // metadata must never undo a selection or start playback unexpectedly.
    if (!video || video.readyState < 2) {
      video?.pause();
      setMoving(false);
      return;
    }
    video.currentTime = close ? pose * joinTime : returnTime + (1 - pose) * joinTime;
    setMoving(true);
    video.play().catch(() => {
      if (attempt.current === id) setMoving(false);
    });
  }

  function select(i: number) {
    setDetail(i === detail ? null : i);
    if (pose > 0) move(false);
  }

  function slide(event: PointerEvent<HTMLDivElement>) {
    const video = film.current;
    if (!drag.current || !video || !animate) return;
    const dx = event.clientX - drag.current.x;
    if (Math.abs(dx) < 4) return;
    const value = Math.max(0, Math.min(1, drag.current.start - dx / (event.currentTarget.clientWidth * 0.65)));
    attempt.current++;
    video.pause();
    setMoving(false);
    setPose(value);
    video.currentTime = value * joinTime;
  }

  const showVideo = animate && (moving || (pose > 0 && pose < 1));
  return (
    <div className={styles.scene}>
      <div className={styles.stage}>
        <div className={styles.art}
          onPointerDown={(event) => {
            if (!event.isPrimary || event.button !== 0 || (event.target as Element).closest("button")) return;
            drag.current = { x: event.clientX, start: pose };
            event.currentTarget.setPointerCapture(event.pointerId);
          }}
          onPointerMove={slide}
          onLostPointerCapture={() => { drag.current = null; }}
        >
          <Lighting film={film} showVideo={showVideo} still={still}
            alt={part.title + (assembled ? ", assembled" : ", exploded view")} />
          {animate && <video ref={film} src={base + ".mp4"} muted playsInline preload="auto" aria-hidden="true"
            className={showVideo ? styles.visible : styles.hidden}
            onLoadedMetadata={(event) => {
              if (!moving && pose > 0 && pose < 1) event.currentTarget.currentTime = pose * joinTime;
            }}
            onEnded={() => setMoving(false)}
            onPause={() => setMoving(false)}
            onError={() => { setFailed(true); setMoving(false); }} />}
          {!moving && pose < 0.05 && part.details.map(({ x, y, name }, i) => (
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
        <div className={styles.caption}><span>0{index + 1} / 07</span>Inside Delphine</div>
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
