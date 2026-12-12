import { Button } from "@f0rge/ui";
import { Box, Pause, Play, RotateCcw, ZoomIn } from "lucide-react";
import { Lighting } from "./lighting";
import { useEffect, useRef, useState } from "react";
import { media } from "./sections";
import styles from "./flow.module.css";

type Props = {
  reduced: boolean;
  active: boolean;
  onRoom: (button: HTMLButtonElement) => void;
  enlarge: (src: string) => void;
};

const complete = media + "/finale.webp";

export function Finale({ active, reduced, onRoom, enlarge }: Props) {
  const film = useRef<HTMLVideoElement>(null);
  const progress = useRef<HTMLInputElement>(null);
  const [failed, setFailed] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [finished, setFinished] = useState(reduced);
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
  return (
    <div className={styles.finale}>
      <div className={styles.gate}>
        <Lighting still={showComplete ? complete : media + "/opening.webp"}
          alt={showComplete ? "The complete Delphine sofa" : ""} />
        <video ref={film} className={showComplete ? styles.hidden : styles.visible} playsInline muted src={media + "/finale.mp4"} preload={requested ? "auto" : "none"}
          aria-label="All six sections come together" poster={media + "/opening.webp"}
          onPlay={() => { setRequested(true); setFinished(false); setPlaying(true); }}
          onPause={() => setPlaying(false)}
          onError={() => { setFailed(true); setPlaying(false); }}
          onEnded={() => { setFinished(true); if (progress.current) progress.current.value = "1000"; }} />
      </div>
      <div className={styles.endTitle}>
        <div className={styles.caption}><span>07 / 07</span>Inside Delphine</div>
        <h2>Delphine</h2>
      </div>
      <Button className={styles.zoom} aria-label="Enlarge the complete sofa" aria-haspopup="dialog"
        onClick={() => { stop(); enlarge(complete); }}><ZoomIn aria-hidden /></Button>
      <div className={styles.transport}>
        {failed ? <span role="status">Animation unavailable</span> : <>
          <Button variant="ghost" aria-label={(finished ? "Replay" : playing ? "Pause" : "Play") + " assembly"} onClick={toggle}>
            {finished ? <RotateCcw aria-hidden /> : playing ? <Pause aria-hidden /> : <Play aria-hidden />}
          </Button>
          <input ref={progress} type="range" min={0} max={1000} defaultValue={reduced ? 1000 : 0}
            aria-label="Sofa assembly progress" disabled={!requested}
            onChange={(event) => {
              const video = film.current!;
              stop();
              if (!video.duration) return;
              const fraction = event.currentTarget.valueAsNumber / 1000;
              video.currentTime = video.duration * fraction;
              setFinished(fraction === 1);
            }} />
        </>}
        <Button aria-haspopup="dialog" className={styles.room}
          onClick={(event) => { stop(); onRoom(event.currentTarget); }}>
          <Box aria-hidden />View in room
        </Button>
      </div>
    </div>
  );
}
