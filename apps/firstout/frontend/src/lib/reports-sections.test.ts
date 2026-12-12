import { describe, expect, it } from "vitest";
import { REPORT_TABS, reportsView } from "./reports-sections";

const labels = (section: string | null) => reportsView(section).tabs.map((tab) => tab.label);

describe("reports sections", () => {
  it("shows only the section's tabs", () => {
    expect(labels("sales")).toEqual(["Sales by SKU", "Criticality", "Sales VAT"]);
    expect(labels("stock")).toEqual(["Stock valuation", "Aged stock", "Lead times"]);
  });

  it("shows all six without a section, so old links keep working", () => {
    expect(labels(null)).toHaveLength(6);
    expect(labels("unknown")).toEqual(REPORT_TABS.map((tab) => tab.label));
    expect(reportsView(null).title).toBe("Reports");
    expect(reportsView(null).sectionLabel).toBeNull();
  });

  it("titles the page after the section", () => {
    expect(reportsView("sales").title).toBe("Sales reports");
    expect(reportsView("stock").title).toBe("Stock reports");
  });

  it("selects the remembered tab within the section, else the first", () => {
    expect(reportsView("sales", "sales-vat").selected).toBe(2);
    expect(reportsView("sales", "journals").selected).toBe(0);
    expect(reportsView(null, "sales-vat").selected).toBe(5);
    expect(reportsView("stock", null).selected).toBe(0);
  });

  it("shows only the date controls the visible reports read", () => {
    expect(reportsView("stock").rangeLabels).toBeNull();
    expect(reportsView("sales").rangeLabels).toEqual({ from: "From (Sales by SKU, Criticality, Sales VAT)", to: "To (Sales by SKU, Criticality, Sales VAT)" });
    expect(reportsView(null).rangeLabels).not.toBeNull();
  });

  it("requests only the selected report, including on legacy links", () => {
    expect(reportsView("stock").activeTab).toBe("stock-valuation");
    expect(reportsView("stock", "lead-times").activeTab).toBe("lead-times");
    expect(reportsView("sales", "lead-times").activeTab).toBe("sales-by-sku");
    expect(reportsView(null).activeTab).toBe("stock-valuation");
  });
});
