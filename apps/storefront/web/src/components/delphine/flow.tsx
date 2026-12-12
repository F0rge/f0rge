"use client";

import { Button, useMediaQuery } from "@f0rge/ui";
import { ArrowDown, ArrowUp, Play, X, ZoomIn, ZoomOut } from "lucide-react";
import Image from "next/image";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Finale } from "./finale";
import { Piece } from "./piece";
import { chapterAt, chapters, sections } from "./sections";
import styles from "./flow.module.css";

type Props = {
  title: string;
  price: string;
  purchase: ReactNode;
  onRoom: (button: HTMLButtonElement) => void;
};

function visit(id: string) {
  const target = document.getElementById(id);
  target?.focus({ preventScroll: true });
  target?.scrollIntoView({ block: "start", behavior: "instant" });
}

export function DelphineFlow({ title, price, purchase, onRoom }: Props) {
  const tour = useRef<HTMLElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [zoom, setZoom] = useState(false);
  const [image, setImage] = useState("");
  const [{ index, joined }, setPosition] = useState(chapterAt(0));
  const [active, setActive] = useState(false);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const final = index === sections.length;

  // Stick to native page scrolling. The spare chapter at the end gives the
  // finale time to play before the delivery section pushes it off screen.
  useEffect(() => {
    const region = tour.current!;
    const panel = frame.current!;
    let raf = 0;
    let top = 0;
    let step = 0;
    function update() {
      raf = 0;
      const bounds = region.getBoundingClientRect();
      setActive(bounds.top < innerHeight * 0.45 && bounds.bottom > top);
      if (!step) return;
      const position = chapterAt((top - bounds.top) / step);
      setPosition((previous) => previous.index === position.index && previous.joined === position.joined
        ? previous : position);
    }
    function scroll() { if (!raf) raf = requestAnimationFrame(update); }
    function measure() {
      top = parseFloat(getComputedStyle(panel).top) || 0;
      step = (region.offsetHeight - panel.offsetHeight) / chapters.length;
      scroll();
    }
    const observer = new ResizeObserver(measure);
    observer.observe(region);
    observer.observe(panel);
    window.addEventListener("scroll", scroll, { passive: true });
    measure();
    return () => {
      observer.disconnect();
      window.removeEventListener("scroll", scroll);
      cancelAnimationFrame(raf);
    };
  }, []);

  function jump(i: number) {
    const region = tour.current!;
    const panel = frame.current!;
    const distance = (region.offsetHeight - panel.offsetHeight) / chapters.length;
    const top = parseFloat(getComputedStyle(panel).top) || 0;
    if (distance) window.scrollBy({ top: region.getBoundingClientRect().top - top + i * distance, behavior: "instant" });
    setPosition(chapterAt(i));
    nav.current?.querySelectorAll("button")[i].focus({ preventScroll: true });
  }

  function enlarge(src: string) {
    setImage(src);
    setZoom(false);
    dialog.current?.showModal();
  }

  return (
    <section id="inside-delphine" ref={tour} className={styles.tour} aria-label="Inside Delphine" tabIndex={-1}>
      <div className={styles.frame} ref={frame}>
        <div className={styles.dock}>
          <Button variant="ghost" onClick={() => visit("product-title")} aria-label={`${title} product details`}>
            <ArrowUp aria-hidden />{title}
          </Button>
          <Button variant="ghost" aria-label="Delivery and returns" onClick={() => visit("product-delivery")}>
            <span>Delivery and returns</span><ArrowDown aria-hidden />
          </Button>
          <strong>{price}</strong>
          {active && purchase}
        </div>
        <div className={styles.card}>
          {final ? <Finale key={String(reduced)} active={active} reduced={reduced} onRoom={onRoom} enlarge={enlarge} /> :
            <Piece key={index} index={index} joined={reduced ? 0 : joined} active={active} reduced={reduced}
              next={() => jump(index + 1)} enlarge={enlarge} />}
          <div className={styles.index} ref={nav} role="group" aria-label="Sofa sections"
            onKeyDown={(event) => {
              if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
              event.preventDefault();
              const focused = Array.from(event.currentTarget.querySelectorAll("button")).indexOf(event.target as HTMLButtonElement);
              jump((focused + (event.key === "ArrowRight" ? 1 : -1) + chapters.length) % chapters.length);
            }}>
            {chapters.map((name, i) => <Button key={name} variant="ghost" aria-pressed={i === index}
              aria-label={`0${i + 1} ${name}`} onClick={() => jump(i)}>
              <span>0{i + 1}</span>{" "}<b>{name}</b>{i === sections.length && <Play aria-hidden fill="currentColor" />}
            </Button>)}
          </div>
        </div>
        <p className={styles.note}>Illustration of the design. Sections are shown separately for clarity.</p>
      </div>
      <dialog ref={dialog} aria-label="Enlarged sofa diagram" className={styles.viewer} onClose={() => setImage("")}>
        <div className={styles.tools}>
          <Button aria-label={zoom ? "Zoom out" : "Zoom in"} onClick={() => setZoom(!zoom)}>
            {zoom ? <ZoomOut aria-hidden /> : <ZoomIn aria-hidden />}
          </Button>
          <Button aria-label="Close enlargement" onClick={() => dialog.current?.close()}><X aria-hidden /></Button>
        </div>
        {image && <div className={styles.pane} data-zoomed={zoom}>
          <Image unoptimized draggable={false} src={image} alt={final ? title : sections[index].title}
            width={final ? 3400 : 2150} height={final ? 2125 : 2227} />
        </div>}
      </dialog>
    </section>
  );
}
