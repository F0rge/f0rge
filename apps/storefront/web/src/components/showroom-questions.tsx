"use client";

import { ArrowLeft, ArrowRight } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import styles from "./showroom-questions.module.css";

const compactLayout = "(max-width: 760px)";

export interface ShowroomQuestion {
  label: string;
  question: string;
  answer: ReactNode;
}

export function ShowroomQuestions({ questions }: { questions: ShowroomQuestion[] }) {
  const [active, setActive] = useState(() => Math.max(0, questions.findIndex(({ label }) => label === "Delivery")));
  const rail = useRef<HTMLDivElement>(null);
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);
  const previousLeft = useRef<number[] | null>(null);
  const touch = useRef<{ id: number; x: number; y: number } | null>(null);
  const suppressSwipeClick = useRef(false);
  const revealSwipeResult = useRef(false);

  useLayoutEffect(() => {
    const strip = rail.current;
    const selected = tabs.current[active];
    if (!strip || !selected) return;

    const compact = window.matchMedia(compactLayout);
    const previous = previousLeft.current;
    previousLeft.current = null;
    if (previous && !compact.matches && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      tabs.current.forEach((tab, index) => {
        if (!tab) return;
        for (const animation of tab.getAnimations()) {
          if (animation.id === "showroom-question-slide") animation.cancel();
        }
        const offset = previous[index] - tab.getBoundingClientRect().left;
        if (Math.abs(offset) > 1) {
          tab.animate([{ transform: `translateX(${offset}px)` }, { transform: "none" }], {
            id: "showroom-question-slide", duration: 260, easing: "cubic-bezier(.22,.8,.24,1)",
          });
        }
      });
    }

    function revealTab() {
      if (!compact.matches || !strip || !selected) return;
      const left = selected.getBoundingClientRect().left - strip.getBoundingClientRect().left;
      if (left < 0 || left + selected.offsetWidth > strip.clientWidth) {
        strip.scrollLeft += left - (strip.clientWidth - selected.offsetWidth) / 2;
      }
    }
    revealTab();
    if (revealSwipeResult.current) {
      revealSwipeResult.current = false;
      const panel = document.getElementById(`faq-panel-${active}`);
      const topInset = parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0;
      if (panel && panel.getBoundingClientRect().bottom <= topInset) {
        // A shorter answer can end above the viewport after a swipe near the bottom of Returns.
        panel.scrollIntoView({ block: "start", behavior: "instant" });
      }
    }
    const observer = new ResizeObserver(revealTab);
    observer.observe(strip);
    return () => observer.disconnect();
  }, [active]);

  useEffect(() => {
    // A second finger can land outside the answer while the first is still on it.
    function pointerDown(event: globalThis.PointerEvent) {
      suppressSwipeClick.current = false;
      if (event.pointerType === "touch" && touch.current && event.pointerId !== touch.current.id) touch.current = null;
    }
    document.addEventListener("pointerdown", pointerDown, true);
    return () => document.removeEventListener("pointerdown", pointerDown, true);
  }, []);

  function select(index: number, focus = false) {
    const next = (index + questions.length) % questions.length;
    if (next !== active) {
      previousLeft.current = tabs.current.map((tab) => tab?.getBoundingClientRect().left ?? 0);
      touch.current = null;
      setActive(next);
    }
    if (focus) tabs.current[next]?.focus({ preventScroll: true });
  }

  function navigate(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    let next: number;
    switch (event.key) {
      case "ArrowLeft": next = index - 1; break;
      case "ArrowRight": next = index + 1; break;
      case "Home": next = 0; break;
      case "End": next = questions.length - 1; break;
      default: return;
    }
    event.preventDefault();
    select(next, true);
  }

  function startSwipe(event: PointerEvent) {
    if (event.pointerType === "touch" && event.isPrimary && window.matchMedia(compactLayout).matches) {
      touch.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
    }
  }

  function trackSwipe(event: PointerEvent) {
    const start = touch.current;
    if (!start || start.id !== event.pointerId) return;
    const vertical = Math.abs(event.clientY - start.y);
    if (vertical > 12 && vertical >= Math.abs(event.clientX - start.x)) touch.current = null;
  }

  function finishSwipe(event: PointerEvent) {
    const start = touch.current;
    if (!start || start.id !== event.pointerId) return;
    touch.current = null;
    const dx = event.clientX - start.x;
    if (Math.abs(dx) < 48 || Math.abs(dx) <= Math.abs(event.clientY - start.y) * 1.35) return;
    // Some mobile browsers synthesize a click on the original link after pointerup.
    suppressSwipeClick.current = true;
    revealSwipeResult.current = true;
    select(active + (dx < 0 ? 1 : -1));
  }

  const columns = questions.map((_, index) => index === active ? "var(--spine) minmax(0, 1fr)" : "var(--spine)").join(" ");

  return (
    <section className={styles.section} data-reveal aria-labelledby="faq-title">
      <header className={styles.header}>
        <div>
          <h2 id="faq-title">Questions</h2>
          <p>About the showroom, delivery and returns.</p>
        </div>
        <div className={styles.controls}>
          <span className={styles.count} aria-live="polite" aria-atomic="true">
            {active + 1}<span aria-hidden="true"> / </span><span className="sr-only"> of </span>{questions.length}
          </span>
          <button type="button" aria-label="Previous question" onClick={() => select(active - 1)}><ArrowLeft size={17} aria-hidden="true" /></button>
          <button type="button" aria-label="Next question" onClick={() => select(active + 1)}><ArrowRight size={17} aria-hidden="true" /></button>
        </div>
      </header>
      <div className={styles.folder} style={{ gridTemplateColumns: columns }} onClickCapture={(event) => {
        if (suppressSwipeClick.current && event.detail !== 0) {
          suppressSwipeClick.current = false;
          event.preventDefault();
          event.stopPropagation();
        }
      }}>
        <div ref={rail} className={styles.rail} role="tablist" aria-labelledby="faq-title">
          {questions.map(({ label }, index) => (
            <button key={label} type="button" role="tab" className={styles.tab}
              ref={(node) => { tabs.current[index] = node; }}
              id={`faq-tab-${index}`} aria-controls={`faq-panel-${index}`}
              aria-selected={index === active} tabIndex={index === active ? 0 : -1}
              style={{ gridColumn: index + (index > active ? 2 : 1) }}
              onClick={() => select(index)} onKeyDown={(event) => navigate(event, index)}>
              <span>{label}</span>
            </button>
          ))}
        </div>
        {questions.map(({ label, question, answer }, index) => (
          <article key={label} id={`faq-panel-${index}`} aria-labelledby={`faq-tab-${index}`}
            role="tabpanel" tabIndex={0} hidden={index !== active}
            className={styles.panel} style={{ gridColumn: index + 2 }}
            onPointerDown={startSwipe} onPointerMove={trackSwipe} onPointerUp={finishSwipe}
            onPointerCancel={() => { touch.current = null; }} onLostPointerCapture={() => { touch.current = null; }}>
            <h3>{question}</h3>
            <div className={styles.answer}>{answer}</div>
          </article>
        ))}
      </div>
    </section>
  );
}
