"use client";

import Image from "next/image";
import { Button } from "@f0rge/ui";
import { ArrowLeft } from "lucide-react";
import { useRouter } from "next/navigation";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { Entry, Room } from "./room-data";
import type { Snapshot } from "./viewer/room";
import styles from "./room.module.css";

type Props = { entry: Entry; listings: Room["listings"]; onClose: () => void };

export function RoomDialog({ entry, listings, onClose }: Props) {
  const router = useRouter();
  const dialog = useRef<HTMLDialogElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const still = useRef<HTMLCanvasElement>(null);
  const snapshot = useRef<Snapshot | null>(null);
  const saved = useRef<ReturnType<Snapshot> | null>(null);
  const [fine, setFine] = useState(false);
  const [status, setStatus] = useState<"loading" | "ready" | "stills" | "failed">("loading");
  const [nested, setNested] = useState(false);
  const [message, setMessage] = useState("");
  const visit = useEffectEvent((href?: string) => {
    if (href) {
      router.replace(href);
      onClose();
    } else back();
  });

  function back() {
    if (window.history.state?.room && location.hash === "#lounge") window.history.back();
    else onClose();
  }

  useLayoutEffect(() => {
    const modal = dialog.current!;
    const root = document.documentElement;
    const previous = root.style.overflow;
    root.style.overflow = "hidden";
    modal.showModal();
    return () => {
      root.style.overflow = previous;
      modal.close();
    };
  }, []);

  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => setMessage(""), 4000);
    return () => clearTimeout(timer);
  }, [message]);

  useLayoutEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const frame = document.createElement("iframe");
    frame.title = "Interactive Delphine lounge";
    function fallback() {
      if (signal.aborted) return;
      if (fine) {
        setFine(false);
        setStatus("loading");
        setMessage("Fine detail unavailable. Restoring smooth view.");
      } else setStatus("stills");
    }

    async function open() {
      const [{ roomDocument }, { mountRoom }, products] = await Promise.all([
        import("./room-document"),
        import("./viewer/room"),
        listings,
      ]);
      if (signal.aborted) return;
      const loaded = new Promise<void>((resolve) => {
        frame.onload = () => resolve();
        frame.srcdoc = roomDocument;
        surface.current!.append(frame);
      });
      await loaded;
      if (signal.aborted) return;
      const capture = await mountRoom(frame.contentDocument!, {
        entry,
        listings: products,
        fine,
        saved: saved.current,
        signal,
        visit,
        onFallback: fallback,
        onDialog: setNested,
      });
      if (signal.aborted || !capture) return;
      snapshot.current = capture;
      setStatus("ready");
    }

    const timer = setTimeout(() => {
      if (signal.aborted || snapshot.current) return;
      if (fine) fallback();
      else setMessage("The lounge is taking longer to open. You can go back at any time.");
    }, 20000);
    open()
      .catch(() => {
        if (signal.aborted) return;
        if (fine) fallback();
        else setStatus("failed");
      })
      .finally(() => clearTimeout(timer));
    return () => {
      clearTimeout(timer);
      controller.abort();
      snapshot.current = null;
      frame.remove();
    };
  }, [entry, listings, fine]);

  function switchMode() {
    if (!snapshot.current) return;
    saved.current = snapshot.current(still.current);
    setStatus("loading");
    setFine(!fine);
  }

  return (
    <dialog
      ref={dialog}
      className={styles.tour}
      aria-label="The Delphine lounge"
      onCancel={(event) => {
        event.preventDefault();
        back();
      }}
    >
      <div className={styles.head}>
        <Button variant="ghost" className={styles.back} aria-label={`Back to ${entry.name}`} onClick={back}>
          <ArrowLeft className="size-5" aria-hidden="true" />
          <span>Back to {entry.name}</span>
        </Button>
        <span className={styles.title}>The Delphine lounge</span>
        <Button
          variant="ghost"
          className={styles.fine}
          role="switch"
          aria-checked={fine}
          aria-describedby="fine-help"
          hidden={nested || status === "stills" || status === "failed"}
          disabled={status !== "ready"}
          onClick={switchMode}
        >
          Fine detail
          <i aria-hidden="true" />
        </Button>
        <span className="sr-only" id="fine-help">
          Richer textures and live reflections. Uses more graphics power.
        </span>
      </div>
      <div className={styles.experience}>
        <div ref={surface} />
        <div className={styles.poster} hidden={status !== "loading" && status !== "failed"}>
          <Image unoptimized width={1400} height={900} src="/room/Delphine-II.webp" alt="" />
          <canvas ref={still} />
          <span role="status">
            {status === "failed"
              ? "The lounge could not load. Go back to browse the product photos."
              : fine
                ? "Preparing fine detail…"
                : "Preparing the lounge…"}
          </span>
        </div>
        {message && (
          <span className={styles.message} role="status">
            {message}
          </span>
        )}
      </div>
    </dialog>
  );
}
