import { useEffect, useRef } from "react";
import { Button } from "@carbon/react";
import { ChevronLeft, ChevronRight, Locked, Unlocked } from "@carbon/icons-react";
import { lockState, monthAt, monthLabel, monthRange, vatRange, type Range } from "@/lib/books-period";
import type { Period } from "../books/period-bar";

export function Timeline({
  p,
  months,
  selected,
  mode,
  choose,
}: {
  p: Period;
  months: string[];
  selected: string;
  mode: string;
  choose: (mode: string, date: string) => void;
}) {
  const strip = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const parent = strip.current;
    const active = parent?.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (active && parent)
      parent.scrollLeft +=
        active.getBoundingClientRect().left -
        parent.getBoundingClientRect().left -
        (parent.clientWidth - active.offsetWidth) / 2;
  }, [mode, selected]);
  const seen = new Set<string>();
  const brackets: { range: Range; start: number; span: number; state: string }[] = [];
  for (const [i, month] of months.entries()) {
    const r = vatRange(month, p.vat);
    if (seen.has(r.from)) continue;
    seen.add(r.from);
    const saved = p.vat.find((v) => v.period_from === r.from);
    brackets.push({
      range: r,
      start: i + 1,
      span: months.filter((m) => m >= r.from && m <= r.to).length,
      state:
        saved?.status === "locked"
          ? "Locked"
          : saved?.status === "due"
            ? "Due"
            : saved
              ? "Open"
              : "Not started",
    });
  }
  return (
    <div className="book-card book-stack">
      <div className="book-between">
        <div>
          <h2>
            Financial year {monthLabel(months[0], true)} to {monthLabel(months[11], true)}
          </h2>
          <p>Choose a month to lock or reopen it, or a VAT period to prepare its worksheet.</p>
        </div>
        <div className="book-row">
          {[-12, 12].map((offset) => (
            <Button
              key={offset}
              size="sm"
              kind="ghost"
              renderIcon={offset < 0 ? ChevronLeft : ChevronRight}
              iconDescription={offset < 0 ? "Previous financial year" : "Next financial year"}
              hasIconOnly
              onClick={() => choose("books", monthAt(months[0], offset))}
            />
          ))}
        </div>
      </div>
      <div ref={strip} className="book-scroll">
        <div className="period-timeline">
          {months.map((m) => {
            const state = lockState(monthRange(m), p.books);
            return (
              <button
                key={m}
                className={state === "Open" ? "open" : ""}
                aria-pressed={mode === "books" && monthAt(selected) === m}
                onClick={() => choose("books", m)}
              >
                <strong>{monthLabel(m, true)}</strong>
                <span>
                  {state === "Open" ? <Unlocked /> : <Locked />}
                  {state}
                </span>
              </button>
            );
          })}
          {brackets.map(({ range: r, start, span, state }) => (
            <button
              key={r.from}
              className="vat-bracket"
              style={{ gridColumn: start + " / span " + span, gridRow: 2 }}
              aria-pressed={mode === "vat" && selected === r.from}
              onClick={() => choose("vat", months[start - 1])}
            >
              <strong>
                VAT {monthLabel(r.from, true).slice(0, 3)}–{monthLabel(r.to, true).slice(0, 3)}
              </strong>
              <span>{state}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
