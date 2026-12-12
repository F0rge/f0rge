import { useState, useEffect, useRef } from "react";
import { Search, Toggle } from "@carbon/react";
import { ChevronRight, ChevronDown } from "@carbon/icons-react";
import { sum } from "@/lib/books-maths";
import { formatDate } from "@/lib/dates";
import { ACCOUNT_TYPES } from "@/lib/api";
import type { Period, LedgerAccount } from "../books/period-bar";
import { Natural } from "./natural";
import "./ledger.css";

function Total({ rows }: { rows: LedgerAccount[] }) {
  return (
    <span className="book-numeric">
      {rows.some((row) => row.closing === null) ? (
        "—"
      ) : (
        <Natural value={sum(rows.map((row) => row.closing))} type={rows[0].type} />
      )}
    </span>
  );
}
function AccountGroup({
  label,
  rows,
  p,
  fold = false,
  reveal = false,
}: {
  label: string;
  rows: LedgerAccount[];
  p: Period;
  fold?: boolean;
  reveal?: boolean;
}) {
  const [expanded, setExpanded] = useState(!fold);
  const open = expanded || reveal;
  const regular = rows.filter((a) => fold || !/^5[12][1-7]0$/.test(a.code));
  return (
    <div>
      <button className="tree-group book-toggle" aria-expanded={open} onClick={() => setExpanded(!open)}>
        {open ? <ChevronDown /> : <ChevronRight />}
        <span>{label}</span>
        <Total rows={rows} />
      </button>
      {open && (
        <>
          {regular.map((a) => (
            <a
              key={a.id}
              href={p.account(a.code)}
              aria-current={p.search.get("account") === a.code ? "page" : undefined}
              className="tree-account"
            >
              <span>{a.code}</span>
              <span>
                {a.name}
                {a.is_archived ? " (Archived)" : ""}
              </span>
              <span className="book-numeric">
                {a.closing === null ? "—" : <Natural value={a.closing} type={a.type} />}
              </span>
            </a>
          ))}
          {!fold &&
            ["51", "52"].map((prefix) => {
              const matches = rows.filter((a) => a.code.startsWith(prefix) && !regular.includes(a));
              return matches.length ? (
                <AccountGroup
                  key={prefix}
                  label={
                    (prefix === "51" ? "Stock adjustments" : "Count variances") +
                    ", " +
                    matches.length +
                    " accounts"
                  }
                  rows={matches}
                  p={p}
                  fold
                  reveal={reveal || matches.some((a) => a.code === p.search.get("account"))}
                />
              ) : null;
            })}
        </>
      )}
    </div>
  );
}
export function AccountTree({
  p,
  rows,
  selected,
}: {
  p: Period;
  rows: LedgerAccount[];
  selected: string | null;
}) {
  const [filter, setFilter] = useState(""),
    [empty, setEmpty] = useState(false);
  const tree = useRef<HTMLElement>(null);
  useEffect(() => {
    const container = tree.current;
    const item = container?.querySelector<HTMLElement>('[aria-current="page"]');
    if (item && container)
      container.scrollTop +=
        item.getBoundingClientRect().top - container.getBoundingClientRect().top - container.clientHeight / 2;
  }, [selected]);
  const query = filter.trim().toLowerCase();
  const found = rows.filter((a) =>
    query
      ? (a.code + " " + a.name).toLowerCase().includes(query)
      : a.code === selected || (!a.is_archived && (empty || a.active || Number(a.closing) !== 0)),
  );
  return (
    <aside className="book-card book-stack">
      <div>
        <h2>Chart of accounts</h2>
        <p className="book-muted">Balances at {formatDate(p.range.to)}</p>
      </div>
      <Search
        size="md"
        labelText="Find an account or code"
        placeholder="Find an account or code"
        value={filter}
        onChange={(e) => setFilter(e.target.value)}
        onClear={() => setFilter("")}
      />
      <Toggle
        id="tree-empty"
        size="sm"
        labelA="Show accounts with no activity"
        labelB="Show accounts with no activity"
        toggled={empty}
        onToggle={setEmpty}
      />
      <a href={p.href("/ledger")} className="tree-account" aria-current={!selected ? "page" : undefined}>
        All journals
      </a>
      <nav ref={tree} className="account-tree" aria-label="Accounts by type">
        {ACCOUNT_TYPES.map(({ value, label }) => {
          const group = found.filter((a) => a.type === value);
          return group.length ? (
            <AccountGroup
              key={value}
              label={
                value === "liability"
                  ? "Liabilities"
                  : value === "income" || value === "equity"
                    ? label
                    : label + "s"
              }
              rows={group}
              p={p}
              reveal={!!query}
            />
          ) : null;
        })}
        {!found.length && <p>No matching accounts.</p>}
      </nav>
    </aside>
  );
}
