import { Button } from "@f0rge/ui";
import { Box, Images, Pause, Play, RotateCcw, ZoomIn } from "lucide-react";
import { Lighting } from "./lighting";
import { useEffect, useRef, useState } from "react";
import type { Tour } from "./scrub";
import styles from "./flow.module.css";

type Props = {
  product: Tour;
  onPhotos: () => void;
  reduced: boolean;
  active: boolean;
  onRoom?: (button: HTMLButtonElement) => void;
  enlarge: (src: string) => void;
};

export function Finale({ product, active, reduced, onRoom, onPhotos, enlarge }: Props) {
  const { name, sections, kind, media, finaleTitle, finaleBody } = product;
  const complete = media + "/finale.webp";
  const count = sections.length + 1;
  const label = kind === "bed" ? "Bed" : "Sofa";
  const film = useRef<HTMLVideoElement>(null);
  const progress = useRef<HTMLInputElement>(null);
  const [failed, setFailed] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [finished, setFinished] = useState(reduced);
  const [completeReady, setCompleteReady] = useState(false);
  const [requested, setRequested] = useState(!reduced && active);
  const automatic = useRef<number | undefined>(undefined);

  function stop() {
    window.clearTimeout(automatic.current);
    film.current?.pause();
  }

  useEffect(() => {
    const video = film.current!;
    const pause = () => { if (document.hidden) stop(); };
    document.addEventListener("visibilitychange", pause);
    // Give the opening composition a moment to settle before the camera moves.
    automatic.current = reduced || !active ? undefined : window.setTimeout(() => {
      if (!document.hidden && !video.currentTime && video.paused) void video.play().catch(() => setPlaying(false));
    }, 420);
    return () => {
      window.clearTimeout(automatic.current);
      document.removeEventListener("visibilitychange", pause);
      video.pause();
    };
  }, [active, reduced]);

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    function tick() {
      const video = film.current;
      if (video?.duration && progress.current) {
        progress.current.value = String(Math.round(video.currentTime / video.duration * 1000));
      }
      frame = requestAnimationFrame(tick);
    }
    tick();
    return () => cancelAnimationFrame(frame);
  }, [playing]);

  function toggle() {
    const video = film.current!;
    window.clearTimeout(automatic.current);
    if (!video.paused) return video.pause();
    if (finished) video.currentTime = 0;
    setRequested(true);
    void video.play().catch(() => setPlaying(false));
  }

  const showComplete = failed || finished || !active;
  // Keep the last decoded frame visible until the still is ready, including
  // when the shopper drags the assembly slider straight to the end.
  const holdLastFrame = active && !failed && finished && requested && !completeReady;
  return (
    <div className={styles.finale}>
      <div className={styles.film}>
        <div className={styles.gate}>
          <Lighting still={showComplete ? complete : media + "/opening.webp"}
            onReady={() => setCompleteReady(showComplete)}
            alt={showComplete ? `The complete ${name} ${kind}` : ""} />
          <video ref={film} className={showComplete && !holdLastFrame ? styles.hidden : styles.visible} playsInline muted src={media + "/finale.mp4"} preload={requested ? "auto" : "none"}
            aria-label={sections.length === 6 ? "All six sections come together" : "All three sections come together"} poster={media + "/opening.webp"}
            onPlay={() => { setCompleteReady(false); setRequested(true); setFinished(false); setPlaying(true); }}
            onPause={() => setPlaying(false)}
            onError={() => { setFailed(true); setPlaying(false); }}
            onEnded={() => { setFinished(true); if (progress.current) progress.current.value = "1000"; }} />
        </div>
        <Button className={styles.zoom} aria-label={`Enlarge the complete ${kind}`} aria-haspopup="dialog"
          onClick={() => { stop(); enlarge(complete); }}><ZoomIn aria-hidden /></Button>
        <div className={styles.transport}>
          {failed ? <span role="status">Animation unavailable</span> : <>
            <Button variant="ghost" aria-label={(finished ? "Replay" : playing ? "Pause" : "Play") + " assembly"} onClick={toggle}>
              {finished ? <RotateCcw aria-hidden /> : playing ? <Pause aria-hidden /> : <Play aria-hidden />}
            </Button>
            <input ref={progress} type="range" min={0} max={1000} defaultValue={reduced ? 1000 : 0}
              aria-label={label + " assembly progress"} disabled={!requested}
              onChange={(event) => {
                const video = film.current!;
                stop();
                if (!video.duration) return;
                const fraction = event.currentTarget.valueAsNumber / 1000;
                video.currentTime = video.duration * fraction;
                if (fraction < 1) setCompleteReady(false);
                setFinished(fraction === 1);
              }} />
          </>}
          {onRoom ? <Button aria-haspopup="dialog" className={styles.room}
            onClick={(event) => { stop(); onRoom(event.currentTarget); }}>
            <Box aria-hidden />View in room
          </Button> :
            <Button className={styles.room} onClick={() => { stop(); onPhotos(); }}>
              <Images aria-hidden />View photos
            </Button>}
        </div>
      </div>
      <div className={styles.endTitle}>
        <div className={styles.caption}><span>0{count} / 0{count}</span>Inside {name}</div>
        <h2 aria-live="polite">{finaleTitle}</h2>
        {finaleBody && <p>{finaleBody}</p>}
      </div>
    </div>
  );
}
