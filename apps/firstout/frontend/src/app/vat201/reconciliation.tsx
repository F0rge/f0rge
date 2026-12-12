import { InlineNotification } from "@carbon/react";
import type { Vat201Draft } from "@/lib/api";
import { formatDate } from "@/lib/dates";
import { formatZarCents as money } from "@/lib/money";

type Control = NonNullable<Vat201Draft["control"]>;

export function Entries({ entries }: { entries: Control["purchases"] }) {
  return entries.map((entry) => (
    <div key={entry.id} className="book-between vat-entry">
      <a href={"/ledger?record=" + entry.id}>
        {[entry.number, entry.memo, formatDate(entry.date)].filter(Boolean).join(" · ")}
      </a>
      <span>{money(entry.amount)}</span>
    </div>
  ));
}

export function Purchases({ draft }: { draft: Vat201Draft }) {
  const control = draft.control;
  if (!control) return <p>This lock saved totals only. No purchase list was saved.</p>;
  if (!control.purchases.length && control.late_purchases.length && !control.restricted) return null;
  return (
    <div className="book-stack">
      <h3>Input VAT on purchases</h3>
      {control.purchases.length ? (
        <Entries entries={control.purchases} />
      ) : (
        <p>No visible purchases with VAT dated in this period.</p>
      )}
      {control.restricted && <p>Totals include journals you may not be able to view.</p>}
    </div>
  );
}

export function Reconciliation({ draft, href }: { draft: Vat201Draft; href: string }) {
  const control = draft.control;
  if (!control) return null;
  const { opening, closing, difference, settlements, sales_difference, other, other_total } = control;
  const review = other.length > 0 || Number(other_total) !== 0 || Number(sales_difference) !== 0;
  return (
    <section className="book-stack">
      <InlineNotification
        kind={review ? "warning" : "success"}
        lowContrast
        hideCloseButton
        title={review ? "Review movements on VAT control" : "VAT control reconciled"}
        subtitle={`2200 VAT control shows ${money(closing)} at period end. This worksheet shows ${money(draft.net_vat_payable)}. Difference ${money(difference)}.`}
      />
      <div>
        <div className="book-between">
          <span>Balance from earlier periods</span>
          <span>{money(opening)}</span>
        </div>
        <div className="book-between">
          <span>Less settlements with SARS</span>
          <span>{money(settlements)}</span>
        </div>
        {Number(control.timing) !== 0 && (
          <div className="book-between">
            <span>VAT posted and reported in different periods</span>
            <span>{money(control.timing)}</span>
          </div>
        )}
        {Number(sales_difference) !== 0 && (
          <div className="book-between">
            <span>Sales VAT on 2200 less worksheet output</span>
            <span>{money(sales_difference)}</span>
          </div>
        )}
        <div className="book-between">
          <span>Other movements on 2200</span>
          <span>{money(other_total)}</span>
        </div>
        <Entries entries={other} />
        <a href={href}>View 2200 VAT control</a>
        {control.restricted && <p>Totals include journals you may not be able to view.</p>}
      </div>
    </section>
  );
}
