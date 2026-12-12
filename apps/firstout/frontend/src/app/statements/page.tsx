"use client";
import { useState, useRef, Suspense } from "react";
import { Button, InlineNotification, Tab, Tabs, TabList, TabPanels, TabPanel } from "@carbon/react";
import { useQueryClient } from "@tanstack/react-query";
import { Copy, Printer, Renew } from "@carbon/icons-react";
import { downloadCashSummaryCsv, downloadTrialBalanceCsv } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { safeCell } from "@/lib/csv";
import { can } from "@/lib/permissions";
import { rangeLabel, statementTabs } from "@/lib/books-period";
import { PeriodBar, useBooksPeriod } from "../books/period-bar";
import { ProfitLoss } from "./profit-loss";
import { BalanceSheet } from "./balance-sheet";
import { TrialBalance } from "./trial-balance";
import { Cash } from "./cash";
import { Aged } from "./aged";
import { Journals } from "./journals";
import "./statements.css";

export default function StatementsPage() {
  return (
    <Suspense>
      <Statements />
    </Suspense>
  );
}
function Statements() {
  const p = useBooksPeriod(),
    { user } = useAuth();
  const client = useQueryClient();
  const tabs = Object.entries(statementTabs);
  const index = Math.max(
    0,
    tabs.findIndex(([id]) => id === p.search.get("tab")),
  );
  const tab = tabs[index][0];
  const [message, setMessage] = useState("");
  const content = useRef<HTMLDivElement>(null);
  const permitted = can(user, "stock.cost.view") || !["trial-balance", "balance-sheet"].includes(tab);
  const download =
    tab === "cash-summary"
      ? () => downloadCashSummaryCsv(p.range.from, p.range.to)
      : tab === "trial-balance"
        ? () => downloadTrialBalanceCsv(p.range.to)
        : null;
  async function copy() {
    const rows = Array.from(
      content.current?.querySelectorAll<HTMLTableRowElement>(".book-sheet tr") ?? [],
    ).filter((row) => !row.querySelector("table"));
    if (!rows.length) {
      setMessage("No rows to copy.");
      return;
    }
    const text = rows
      .map((row) =>
        Array.from(row.cells)
          .map((cell) => '"' + safeCell(cell.innerText.trim()).replaceAll('"', '""') + '"')
          .join(","),
      )
      .join("\n");
    try {
      await navigator.clipboard.writeText(text);
      setMessage("Figures copied.");
    } catch {
      setMessage("Could not copy the figures.");
    }
  }
  const panels: Record<string, React.ReactNode> = {
    "profit-loss": <ProfitLoss p={p} />,
    "balance-sheet": <BalanceSheet p={p} />,
    "trial-balance": <TrialBalance p={p} />,
    "aged-ar": <Aged p={p} ar />,
    "aged-ap": <Aged p={p} ar={false} />,
    "cash-summary": <Cash p={p} />,
    journals: <Journals p={p} />,
  };
  return (
    <div className="book-page book-statements">
      <header>
        <h1 className="cds--type-productive-heading-04">Statements</h1>
        <p>Profit and loss, balance sheet and what is owed, with the entries behind every figure.</p>
      </header>
      <PeriodBar p={p} />
      <Tabs
        selectedIndex={index}
        onChange={({ selectedIndex }) => {
          setMessage("");
          p.set({ tab: tabs[selectedIndex][0] });
        }}
      >
        <TabList aria-label="Statements" contained>
          {tabs.map(([id, label]) => (
            <Tab key={id}>{label}</Tab>
          ))}
        </TabList>
        <TabPanels>
          {tabs.map(([key, label]) => (
            <TabPanel key={key}>
              {key === tab &&
                p.ready &&
                (permitted ? (
                  <div className="book-stack">
                    <div className="book-between">
                      <p>
                        {rangeLabel(p.range)}
                        {tab === "profit-loss" ? " · Accrual basis" : ""}
                      </p>
                      <div className="book-row book-actions">
                        {tab !== "journals" && (
                          <Button
                            kind="ghost"
                            size="sm"
                            renderIcon={Renew}
                            onClick={() =>
                              void Promise.all(
                                ["books-ledger", "reports", "ledger"].map((key) =>
                                  client.invalidateQueries({ queryKey: [key] }),
                                ),
                              )
                            }
                          >
                            Refresh
                          </Button>
                        )}
                        {download && (
                          <Button
                            kind="tertiary"
                            size="sm"
                            onClick={() => download().catch((e) => setMessage(e.message))}
                          >
                            Download CSV
                          </Button>
                        )}
                        {tab !== "journals" && (
                          <Button kind="ghost" renderIcon={Copy} size="sm" onClick={() => void copy()}>
                            Copy as CSV
                          </Button>
                        )}
                        <Button kind="ghost" renderIcon={Printer} size="sm" onClick={() => window.print()}>
                          Print view
                        </Button>
                      </div>
                    </div>
                    {message && <p role="status">{message}</p>}
                    <div className="book-card" ref={content} aria-label={label}>
                      {panels[tab]}
                    </div>
                  </div>
                ) : (
                  <InlineNotification
                    kind="info"
                    title="Stock cost access required"
                    subtitle="This statement includes inventory at cost."
                    hideCloseButton
                  />
                ))}
            </TabPanel>
          ))}
        </TabPanels>
      </Tabs>
    </div>
  );
}
