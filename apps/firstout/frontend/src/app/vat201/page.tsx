"use client";
import { Suspense } from "react";
import { Button, InlineNotification } from "@carbon/react";
import { canMutateBooks, type BooksPeriod, type Vat201Period } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { monthAt, monthRange, financialYear, rangeLabel, vatRange } from "@/lib/books-period";
import { useBooksPeriod } from "../books/period-bar";
import { BooksPeriodPanel, CatchUp } from "./books-period-panel";
import { CreatePeriod } from "./controls";
import { Timeline } from "./timeline";
import { Worksheet } from "./worksheet";
import "./vat.css";

export default function Vat201Page() {
  return (
    <Suspense>
      <Periods />
    </Suspense>
  );
}
function bounds(period: BooksPeriod | Vat201Period) {
  return { from: period.period_from, to: period.period_to };
}
function Periods() {
  const p = useBooksPeriod(),
    { user } = useAuth();
  const vat = p.search.get("view") !== "books";
  const record = p.search.get("record"),
    param = p.search.get("selected");
  const existing = (vat ? p.vat : p.books).find((b) => b.id === record);
  const date =
    existing?.period_from ??
    (param && /^\d{4}-\d\d-01$/.test(param) && Number.isFinite(Date.parse(param)) ? param : p.today);
  const year = financialYear(date, p.start);
  const months = Array.from({ length: 12 }, (_, i) => monthAt(year.from, i));
  const range = vat ? vatRange(date, p.vat) : monthRange(date);
  const period = p.vat.find((v) => v.period_from === range.from);
  const overlapping = p.books.filter((b) => b.period_from <= range.to && b.period_to >= range.from);
  const choose = (view: string, selected: string) => p.set({ view, selected, record: null });
  const editable = canMutateBooks(user);
  return (
    <div className="book-page">
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">VAT and periods</h1>
          <p>Prepare the VAT201 figures, then lock what has been filed or closed.</p>
        </div>
      </div>
      {p.error && (
        <InlineNotification
          kind="error"
          title="Could not load periods"
          subtitle={p.error.message}
          hideCloseButton
        />
      )}
      <Timeline p={p} months={months} selected={range.from} mode={vat ? "vat" : "books"} choose={choose} />
      <div className="book-split">
        <div className="book-stack">
          {vat ? (
            period ? (
              <Worksheet key={period.id} p={p} period={period} />
            ) : (
              <section className="book-card book-stack">
                <h2>VAT201 worksheet · {rangeLabel(range)}</h2>
                <p>No VAT period for these dates.</p>
                {editable && <CreatePeriod key={range.from} p={p} range={range} vat />}
              </section>
            )
          ) : overlapping.length ? (
            overlapping.map((b) => <BooksPeriodPanel key={b.id} p={p} range={bounds(b)} period={b} />)
          ) : (
            <BooksPeriodPanel key={range.from} p={p} range={range} />
          )}
        </div>
        <div className="book-card book-stack">
          {editable && <CatchUp key={year.from} months={months} p={p} />}
          {editable && (!vat || period) && (
            <details>
              <summary>Create {vat ? "VAT" : "books"} period</summary>
              <CreatePeriod key={String(vat) + range.from} p={p} range={range} vat={vat} />
            </details>
          )}
          {[
            { view: "books", title: "Books periods", periods: p.books },
            { view: "vat", title: "VAT periods", periods: p.vat },
          ].map(({ view, title, periods }) => (
            <details key={view}>
              <summary>
                {title} ({periods.length})
              </summary>
              {periods.map((b) => (
                <Button
                  kind="ghost"
                  size="sm"
                  key={b.id}
                  onClick={() => p.set({ view, record: b.id, selected: b.period_from })}
                >
                  {rangeLabel(bounds(b))} · {b.status}
                </Button>
              ))}
            </details>
          ))}
        </div>
      </div>
    </div>
  );
}
