"use client";

import { Button, useMediaQuery } from "@f0rge/ui";
import { ArrowDown, ArrowUp, Play, X, ZoomIn, ZoomOut } from "lucide-react";
import Image from "next/image";
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Finale } from "./finale";
import { Piece, type PieceHandle } from "./piece";
import { follow, ScrubFrames } from "./scrub";
import { chapterAt } from "./sections";
import { products, type FlowId } from "./products";
import styles from "./flow.module.css";

type Props = {
  flowId: FlowId;
  title: string;
  price: string;
  purchase: ReactNode;
  onBack: () => void;
  onRoom?: (button: HTMLButtonElement) => void;
};

export function DelphineFlow({ flowId, title, price, purchase, onBack, onRoom }: Props) {
  const product = products[flowId];
  const { name, sections, kind } = product;
  const count = sections.length;
  const chapters = [...sections.map((part) => part.name), "Finale"];
  const label = kind === "bed" ? "Bed" : "Sofa";
  const dimensions = flowId === "delphine"
    ? { part: [2150, 2227], full: [3400, 2125] }
    : { part: [1920, 1920], full: [2880, 1800] };
  const tour = useRef<HTMLElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [zoom, setZoom] = useState(false);
  const [image, setImage] = useState("");
  const [{ index, joined, neighbour }, setPosition] = useState({ ...chapterAt(0, count), neighbour: 0 });
  const piece = useRef<PieceHandle>(null);
  const [frames] = useState(() => new ScrubFrames(product));
  const jumpTo = useRef<(index: number) => void>(null);
  const [active, setActive] = useState(false);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const final = index === count;
  const [imageWidth, imageHeight] = final ? dimensions.full : dimensions.part;

  useEffect(() => {
    // The chapter rail and artwork must both be reachable on entry, including
    // when the dynamic component finishes loading after the tab was selected.
    const region = tour.current!;
    region.focus({ preventScroll: true });
    region.scrollIntoView({ block: "start", behavior: "instant" });
  }, []);

  // Keep the browser in charge of scrolling. One frame loop reads the latest
  // position and eases the artwork towards it, even after a fling reverses.
  useEffect(() => {
    const region = tour.current!;
    const panel = frame.current!;
    let raf = 0;
    let top = 0;
    let step = 0;
    let visible = false;
    let position = 0;
    let target = 0;
    let clock = 0;
    let dirty = true;
    let last = chapterAt(0, count);

    function display(value: number, force = false) {
      const current = chapterAt(value, count);
      if (reduced) current.joined = 0;
      const near = current.index + Math.sign(value - current.index);
      if (force || current.index !== last.index || current.joined !== last.joined) {
        // The mounted section owns its live pose. A reselected tab must
        // explicitly reset it even when its original React props are unchanged.
        if (piece.current?.index === current.index) piece.current.scrub(current.joined, near);
        if (force || piece.current?.index !== current.index) {
          setPosition({ ...current, neighbour: near });
        }
        last = current;
      }
    }

    function update(time: number) {
      raf = 0;
      if (dirty) {
        dirty = false;
        const bounds = region.getBoundingClientRect();
        const active = bounds.top < innerHeight * .45 && bounds.bottom > top;
        if (step) target = Math.max(0, Math.min(count, (top - bounds.top) / step));
        if (active !== visible) {
          visible = active;
          setActive(active);
          position = target;
          display(position, true);
        }
      }
      if (!visible || !step) { clock = 0; return; }
      position = reduced ? target : follow(position, target, clock ? time - clock : 16);
      display(position);
      if (position !== target) {
        clock = time;
        raf = requestAnimationFrame(update);
      } else {
        clock = 0;
      }
    }
    function scroll() {
      dirty = true;
      if (!raf) raf = requestAnimationFrame(update);
    }
    function measure() {
      top = parseFloat(getComputedStyle(panel).top) || 0;
      step = (region.offsetHeight - panel.offsetHeight) / (count + 1);
      scroll();
    }
    jumpTo.current = (i) => {
      if (step) window.scrollBy({ top: region.getBoundingClientRect().top - top + i * step, behavior: "instant" });
      clock = 0;
      position = target = i;
      display(i, true);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(region);
    observer.observe(panel);
    window.addEventListener("scroll", scroll, { passive: true });
    measure();
    return () => {
      jumpTo.current = null;
      observer.disconnect();
      window.removeEventListener("scroll", scroll);
      cancelAnimationFrame(raf);
    };
  }, [count, reduced]);

  useEffect(() => {
    if (!active || reduced || final) frames.dispose();
  }, [active, reduced, final, frames]);
  useEffect(() => () => frames.dispose(), [frames]);

  function jump(i: number) {
    jumpTo.current?.(i);
    nav.current?.querySelectorAll("button")[i].focus({ preventScroll: true });
  }

  function enlarge(src: string) {
    setImage(src);
    setZoom(false);
    dialog.current?.showModal();
  }

  return (
    <section data-product-flow id={`inside-${flowId}`} ref={tour} className={styles.tour} aria-label={`Inside ${name}`} tabIndex={-1}
      data-compact={count === 3 || undefined}
      style={{ "--steps": count + 2, "--finale-scale": product.mobileScale } as CSSProperties}>
      <div className={styles.frame} ref={frame}>
        <div className={styles.dock}>
          <Button variant="ghost" onClick={onBack} aria-label={`${title} product details`}>
            <ArrowUp aria-hidden /><span>{title}</span>
          </Button>
          <Button variant="ghost" aria-label="Delivery and returns" onClick={() => {
            const delivery = document.getElementById("product-delivery");
            delivery?.focus({ preventScroll: true });
            delivery?.scrollIntoView({ block: "start", behavior: "instant" });
          }}>
            <span>Delivery and returns</span><ArrowDown aria-hidden />
          </Button>
          <strong>{price}</strong>
          {active && purchase}
        </div>
        <div className={styles.card}>
          {final ? <Finale key={String(reduced)} product={product} active={active} reduced={reduced} onRoom={onRoom}
            onPhotos={onBack} enlarge={enlarge} /> :
            <Piece key={[index, active, reduced].join("-")} ref={piece} frames={frames} index={index} neighbour={neighbour} joined={reduced ? 0 : joined} active={active} reduced={reduced}
              next={() => jump(index + 1)} enlarge={enlarge} />}
          <div className={styles.index} ref={nav} role="group" aria-label={label + " sections"}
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
        <p className={styles.note}>{product.notice}</p>
      </div>
      <dialog ref={dialog} aria-label={`Enlarged ${kind} diagram`} className={styles.viewer} onClose={() => setImage("")}>
        <div className={styles.tools}>
          <Button aria-label={zoom ? "Zoom out" : "Zoom in"} onClick={() => setZoom(!zoom)}>
            {zoom ? <ZoomOut aria-hidden /> : <ZoomIn aria-hidden />}
          </Button>
          <Button aria-label="Close enlargement" onClick={() => dialog.current?.close()}><X aria-hidden /></Button>
        </div>
        {image && <div className={styles.pane} data-zoomed={zoom}>
          <Image unoptimized draggable={false} src={image} alt={final ? title : sections[index].title}
            width={imageWidth} height={imageHeight} />
        </div>}
      </dialog>
    </section>
  );
}
