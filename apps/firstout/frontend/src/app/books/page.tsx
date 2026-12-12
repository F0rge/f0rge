"use client";
import { Suspense } from "react";
import { Button, InlineNotification } from "@carbon/react";
import { Add } from "@carbon/icons-react";
import { useAuth } from "@/lib/auth";
import { canMutateBooks } from "@/lib/api";
import { PageLoading } from "@/components/page-loading";
import { ProfitLoss } from "../statements/profit-loss";
import { SalesChart } from "./chart";
import { Balances } from "./balances";
import { Notices } from "./notices";
import { useLedger, useBooksPeriod, PeriodBar } from "./period-bar";
import "../statements/statements.css";
import "./overview.css";

export default function BooksPage() {
  return (
    <Suspense>
      <Overview />
    </Suspense>
  );
}
function Overview() {
  const p = useBooksPeriod(),
    { user } = useAuth();
  const { data, error } = useLedger(p);
  return (
    <div className="book-page">
      <div className="firstout-page-header">
        <div>
          <h1 className="cds--type-productive-heading-04">Books</h1>
          <p>How the business is doing and where the money is.</p>
        </div>
        <div className="book-row">
          <Button size="md" kind="secondary" href={p.href("/statements")}>
            Statements
          </Button>
          {canMutateBooks(user) && (
            <Button size="md" renderIcon={Add} href={p.href("/ledger/journals/new")}>
              New journal
            </Button>
          )}
        </div>
      </div>
      <PeriodBar p={p} />
      {error ? (
        <InlineNotification
          kind="error"
          title="Could not load books"
          subtitle={error.message}
          hideCloseButton
        />
      ) : data ? (
        <>
          <div className="book-split overview">
            <div className="book-stack">
              <SalesChart months={data.months} end={p.range.to} />
              <section className="book-card book-stack">
                <div className="book-between">
                  <h2>{data.profit.net_profit === null ? "Sales" : "Profit and loss"}</h2>
                  <a href={p.href("/statements")}>Open the statement</a>
                </div>
                <ProfitLoss compact p={p} />
              </section>
            </div>
            <Balances p={p} accounts={data.accounts} />
          </div>
          <Notices p={p} data={data} />
        </>
      ) : p.valid && !p.error ? (
        <PageLoading label="Loading books…" />
      ) : null}
    </div>
  );
}
