import { QueryClientProvider } from "@tanstack/react-query";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { SupplierLeadTimesTable } from "@/components/lead-times-report";
import type { AgedReport, JournalReport, StockValuationLine, SupplierLeadTimeRow } from "@/lib/api";
import { localIsoDate } from "@/lib/dates";
import { createQueryClient } from "@/lib/query-client";
import StatementsPage from "../statements/page";
import {booksPeriod} from "@/lib/books-period";
import {workspaceIdentity} from "@/lib/record-workspace";
import type {AuthUser} from "@/lib/api";
import { JournalsReportTable, StockValuationTable, journalReportRows } from "./report-tables";

const url = vi.hoisted(() => ({ search: "" }));
const user = vi.hoisted(() => ({
  id: "u", role: "owner", display_name: "Owner", team: { id: "t", name: "Team" }, permissions: [],
}));
vi.mock("next/navigation", () => ({
  usePathname: () => "/statements",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(url.search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user }) }));

function render<P extends object>(screen: ComponentType<P>, props: P, client = createQueryClient()) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(screen, props)));
}
const text = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
const order = (html: string, ...values: string[]) => values.map((value) => text(html).indexOf(value));

const journals: JournalReport = {
  from_date: "2026-12-01",
  to_date: "2026-12-31",
  source: null,
  entries: [
    {
      entry_date: "2026-12-05", journal_number: "J-2", document_type: "credit_note", source: "sales", memo: null,
      status: "posted",
      lines: [
        { account_code: "4000", account_name: "Sales", debit_zar: "100.00", credit_zar: "0.00" },
        { account_code: "4000", account_name: "Sales", debit_zar: "5.00", credit_zar: "0.00" },
      ],
    },
    {
      entry_date: "2026-12-02", journal_number: null, document_type: "manual", source: null, memo: "Opening",
      status: "voided",
      lines: [{ account_code: "1000", account_name: "Bank", debit_zar: "0.00", credit_zar: "105.00" }],
    },
  ],
};

describe("report tables", () => {
  beforeEach(() => { url.search = ""; });

  it("flattens journal lines with a unique key, even for a repeated account", () => {
    const rows = journalReportRows(journals);
    expect(rows.map((row) => row.key)).toEqual(["000000.0000", "000000.0001", "000001.0000"]);
    expect(rows[1]).toMatchObject({ journal_number: "J-2", account_code: "4000", debit_zar: "5.00", status: "posted" });
  });

  it("sorts journals by date, keeps the report's line order on one date and labels the enums", () => {
    const rows = journalReportRows(journals);
    const html = render(JournalsReportTable, { context: rows, rows });
    expect(html).toMatch(/<th aria-sort="ascending"[^>]*><button[^>]*>Date/);
    const [opening, first, second] = order(html, "Opening", "R 100.00", "R 5.00");
    expect(opening).toBeLessThan(first);
    expect(first).toBeLessThan(second);
    expect(text(html)).toContain("Credit note");
    expect(text(html)).toContain("Voided");
    expect(html).toContain('value="sales">sales</option>');
    expect(html).toContain('value="stock_adjustment">Stock adjustment</option>');
  });

  it("filters journals by a quick filter in its own URL keys", () => {
    const rows = journalReportRows(journals);
    url.search = `section=books&tab=journals&journals.filters=${encodeURIComponent(JSON.stringify([{ field: "status", operator: "eq", value: "voided" }]))}`;
    const html = text(render(JournalsReportTable, { context: rows, rows }));
    expect(html).toContain("1 journal line match your filters");
    expect(html).toContain("Opening");
    expect(html).not.toContain("R 100.00");
  });

  it("orders stock valuation by location, then reference", () => {
    const line = (location: string, ref: string, id: string): StockValuationLine => ({
      location_id: `loc-${location}`, location_name: location, sku_id: id, our_ref: ref, name: `${ref} name`,
      on_hand: 1, unit_cost_zar: null, value_zar: "0.00",
    });
    // The SKU ids sort the opposite way to the references.
    const rows = [line("Shop", "B-1", "a"), line("Shop", "A-1", "z"), line("Depot", "C-1", "m")];
    const html = render(StockValuationTable, { context: rows, rows });
    const [depot, a, b] = order(html, "C-1", "A-1", "B-1");
    expect(depot).toBeLessThan(a);
    expect(a).toBeLessThan(b);
    expect(html).toContain('value="Depot">Depot</option>');
  });

  it("reads Weak from n for the lead-time quick filter", () => {
    const supplier = (name: string, n: number): SupplierLeadTimeRow => ({
      supplier_id: name, supplier_name: name, n, median_days: 30, median_last_3_days: 28,
      median_water_days: null, p90_days: null,
    });
    url.search = `supplier-lead-times.filters=${encodeURIComponent(JSON.stringify([{ field: "weak", operator: "eq", value: true }]))}`;
    const html = text(render(SupplierLeadTimesTable, { rows: [supplier("Maker", 2), supplier("Mill", 9)] }));
    expect(html).toContain("1 supplier match your filters");
    expect(html).toContain("Maker");
    expect(html).not.toContain("Mill");
  });
});

describe("statements page", () => {
  beforeEach(() => { url.search = "section=books&tab=aged-ar&aged-ar.size=10"; });

  it("renders sales alone when stock costs are withheld", () => {
    url.search = "tab=profit-loss&compare=none";
    const client = createQueryClient();
    const range = booksPeriod(new URLSearchParams(url.search),localIsoDate(),3,[]).range;
    client.setQueryData(["books-ledger", workspaceIdentity(user as unknown as AuthUser), range], {
      profit: {
        sales:"495.00", income:[{code:"4010",name:"Chairs",amount_zar:"495.00"}],
        gross_profit:null, net_profit:null, cost_of_sales:null, operating_expenses:null,
      },
    });
    const output=text(render(StatementsPage,{},client));
    expect(output).toContain("4010 Chairs");
    expect(output).not.toMatch(/gross profit|net profit|margin|cost of sales|stock at cost/i);
    url.search="tab=trial-balance";
    expect(text(render(StatementsPage,{},client))).toContain("Stock cost access required");
  });

  it("shows the report's total above the paged table and only the open report", () => {
    const report: AgedReport = {
      as_of: localIsoDate(),
      total_zar: "1500.00",
      buckets: [],
      lines: Array.from({ length: 12 }, (_, index) => ({
        document_id:String(index),contact_id:String(index%2),document_number: `INV-${String(index).padStart(2, "0")}`, contact_name: index % 2 ? "Ada" : "Grace",
        issue_date: "2026-10-01", balance_zar: "125.00", days_outstanding: index, bucket: index > 5 ? "1-30" : "current",
      })),
    };
    const client = createQueryClient();
    client.setQueryDefaults(["reports"], { staleTime: Infinity });
    client.setQueryData(["reports", "aged-ar", { onDate: localIsoDate() }, workspaceIdentity(user as unknown as AuthUser)], report);
    const html = render(StatementsPage, {}, client);
    expect(text(html)).toContain("Total outstanding: R 1 500.00");
    expect(html).toMatch(/aria-live="polite">12 invoices/);
    // Oldest first, one page of ten.
    expect(text(html)).toContain("INV-11");
    expect(text(html)).not.toContain("INV-01 ");
    expect(text(html)).toContain("1–30 days");
    expect(html).toContain('value="90+">90+ days</option>');
    expect(html).not.toContain("Aged accounts payable list");
  });
});
