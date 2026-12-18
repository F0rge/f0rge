"use client";
// Loading, error, denied and empty states, and the side panel's Detail layout and tables.
import { Button } from "@carbon/react";
import { ArrowRight, CheckmarkOutline } from "@carbon/icons-react";
import Link from "next/link";
import type { ReactNode } from "react";
import { useAuth } from "@/lib/auth";
import { isAccessDenied } from "@/lib/query-client";
import { canOpen } from "./links";
import s from "./widgets.module.css";

type Q<T> = { data: T | undefined; error: unknown; isPlaceholderData?: boolean; refetch: () => unknown };
export type Shape = "columns" | "bars" | "line" | "small" | "table";

/**
 * The widget once data has arrived; until then a skeleton in the chart's shape (Body) or a line of text (Detail, no
 * `shape`). A failed refresh keeps the figures it has. A denial says so and offers no retry.
 */
export function Gate<T>({ q, shape, children }: { q: Q<T>; shape?: Shape; children: (data: T) => ReactNode }) {
  const state = q.data !== undefined ? children(q.data)
    : isAccessDenied(q.error) ? <Muted>You don’t have access to these figures.</Muted>
    : q.error ? <Failed retry={() => q.refetch()} />
    : shape ? <Loading shape={shape} /> : <Muted>Loading…</Muted>;
  return shape ? <div className={s.body} style={{ opacity: q.isPlaceholderData ? 0.6 : 1 }}>{state}</div> : state;
}
function Loading({ shape }: { shape: Shape }) {
  const heights = [45, 70, 55, 90, 62, 38, 80, 50];
  return (
    <div className={`${s.skeleton} ${s[`sk_${shape}`]}`} aria-busy="true" aria-label="Loading">
      {shape === "small" ? <><i /><i /></> : shape === "columns" ? heights.map((h, i) => <i key={i} style={{ height: `${h}%` }} />)
        : shape === "line" ? <svg viewBox="0 0 100 40" preserveAspectRatio="none"><path d="M0 30 L12 24 L25 27 L37 16 L50 20 L62 11 L75 15 L87 8 L100 12" /></svg>
        : heights.slice(0, 6).map((h, i) => <i key={i} style={{ width: `${h}%` }} />)}
    </div>
  );
}
function Failed({ retry }: { retry: () => void }) {
  return (
    <div className={s.state}>
      <p>Couldn’t load this.</p>
      <Button kind="tertiary" size="sm" onClick={retry}>Try again</Button>
    </div>
  );
}
/** Nothing needs doing. */
export function Good({ children }: { children: ReactNode }) {
  return <div className={s.state}><CheckmarkOutline size={20} aria-hidden="true" className={s.goodIcon} /><p>{children}</p></div>;
}
export function Muted({ children }: { children: ReactNode }) {
  return <div className={s.state}><p>{children}</p></div>;
}

/** `href` only for someone who can open it, else the text alone. */
export function PageLink({ href, className = "cds--link", children }: { href: string; className?: string; children: ReactNode }) {
  const { user } = useAuth();
  return canOpen(user, href) ? <Link className={className} href={href}>{children}</Link> : <>{children}</>;
}

export function Detail({ children, href, link }: { children: ReactNode; href?: string; link?: string }) {
  const { user } = useAuth();
  return (
    <div className={s.detail}>
      {children}
      {href && canOpen(user, href) && <Link className={`cds--link ${s.detailLink}`} href={href}>{link}<ArrowRight size={16} aria-hidden="true" /></Link>}
    </div>
  );
}
/** `caption` is shown; `label` names a table whose heading is already on screen. */
export function Table({ head, rows, caption, label, foot }: {
  head: (string | { t: string; num?: boolean })[]; rows: ReactNode[][]; foot?: ReactNode[];
} & ({ caption: string; label?: never } | { caption?: never; label: string })) {
  const cols = head.map((h) => (typeof h === "string" ? { t: h, num: false } : { num: false, ...h }));
  return (
    <div className={s.tableScroll} tabIndex={0} role="region" aria-label={caption ?? label}>
      <table className={s.table} aria-label={label}>
        {caption && <caption>{caption}</caption>}
        <thead><tr>{cols.map((c, i) => <th key={i} className={c.num ? s.num : undefined} scope="col">{c.t}</th>)}</tr></thead>
        <tbody>{rows.map((r, i) => <tr key={i}>{r.map((cell, j) => <td key={j} className={cols[j]?.num ? s.num : undefined}>{cell}</td>)}</tr>)}</tbody>
        {foot && <tfoot><tr>{foot.map((cell, j) => <td key={j} className={cols[j]?.num ? s.num : undefined}>{cell}</td>)}</tr></tfoot>}
      </table>
    </div>
  );
}
