"use client";

import { Button } from "@f0rge/ui";
import { ArrowLeft } from "lucide-react";
import Image from "next/image";
import { useRouter } from "next/navigation";
import { useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { BrandMark } from "@/components/wordmark";
import type { Entry, Room } from "./room-data";
import type { Study } from "./studies/products";
import { StudyTour } from "./studies/study-tour";
import styles from "./room.module.css";

type Shared = { expanded: boolean; onClose: () => void };
type Lounge = { entry: Entry; listings: Room["listings"] };
type Props = Shared & (Lounge | { study: Study; sku?: string | null });

export function RoomDialog(props: Props) {
  const { expanded, onClose } = props;
  const title = "study" in props ? props.study.design.name : "The Delphine Lounge";
  const name = "study" in props ? "product" : props.entry.name;
  const dialog = useRef<HTMLDialogElement>(null);
  function back() {
    if (expanded && window.history.state?.room && location.hash === "#lounge") window.history.back();
    else onClose();
  }

  useLayoutEffect(() => {
    const modal = dialog.current!;
    // Promote the same frame to the top layer without restarting the WebGL scene.
    if (!expanded) {
      modal.open = true;
      return () => { modal.open = false; };
    }
    const root = document.documentElement;
    const previous = root.style.overflow;
    root.style.overflow = "hidden";
    modal.showModal();
    return () => {
      root.style.overflow = previous;
      modal.close();
    };
  }, [expanded]);

  return (
    <dialog
      ref={dialog}
      data-inline={!expanded || undefined}
      className={styles.tour}
      aria-label={title}
      onCancel={(event) => {
        event.preventDefault();
        back();
      }}
    >
      {expanded && <div className={styles.head}>
        <BrandMark loading="eager" className={styles.brand} />
        <span className={styles.title}>{title}</span>
        <Button variant="ghost" className={styles.back} aria-label={`Back to ${name}`} onClick={back}>
          <ArrowLeft aria-hidden="true" />
          <span>Back to {name}</span>
        </Button>
      </div>}
      {"study" in props
        ? <StudyTour study={props.study} sku={props.sku} expanded={expanded} back={back} />
        : <DelphineLounge entry={props.entry} listings={props.listings} back={back} expanded={expanded} />}
    </dialog>
  );
}

function DelphineLounge({ entry, listings, expanded, back }: Lounge & { expanded: boolean; back: () => void }) {
  const router = useRouter();
  const surface = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState<"opening" | "ready" | "failed">("opening");
  const [transition, setTransition] = useState<string | null>(null);
  const [slow, setSlow] = useState(false);
  const opening = status === "opening";
  const loading = opening ? "Opening the lounge…" : transition;
  const visit = useEffectEvent((href?: string) => {
    if (href) {
      if (expanded) router.replace(href);
      else router.push(href);
    } else back();
  });

  useLayoutEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const frame = document.createElement("iframe");
    frame.title = "Interactive Delphine lounge";
    async function open() {
      const [{ roomDocument }, { mountRoom }, products] = await Promise.all([
        import("./room-document"),
        import("./viewer/room"),
        listings,
      ]);
      if (signal.aborted) return;
      await new Promise<void>((resolve) => {
        frame.onload = () => resolve();
        frame.srcdoc = roomDocument;
        surface.current!.append(frame);
      });
      if (signal.aborted) return;
      await mountRoom(frame.contentDocument!, {
        entry,
        listings: products,
        signal,
        visit,
        onTransition: setTransition,
      });
      if (!signal.aborted) setStatus("ready");
    }

    const timer = setTimeout(() => setSlow(true), 20000);
    open()
      .catch(() => {
        if (!signal.aborted) setStatus("failed");
      })
      .finally(() => clearTimeout(timer));
    return () => {
      clearTimeout(timer);
      controller.abort();
      frame.remove();
    };
  }, [entry, listings]);

  return (
      <div className={styles.experience}>
        <div ref={surface} aria-busy={!!loading} inert={status !== "ready"} />
        {status !== "ready" && (
          <Image className={styles.poster} unoptimized fill src="/room/Delphine-II.webp" alt="" />
        )}
        <div className={styles.loader} data-loading={!!loading} role="status">
          <span className="sr-only">{loading}</span>
          <div className={styles.glass} aria-hidden="true">
            <BrandMark loading="eager" />
            <div className={styles.dots}>
              <i />
              <i />
              <i />
            </div>
          </div>
        </div>
        {(status === "failed" || (opening && slow)) && (
          <span className={styles.message} role="status">
            {status === "failed"
              ? "The lounge could not load. Go back to browse the product photos."
              : "The lounge is taking longer to open. You can go back at any time."}
          </span>
        )}
      </div>
  );
}
