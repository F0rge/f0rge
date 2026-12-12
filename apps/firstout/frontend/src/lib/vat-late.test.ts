import { expect, it } from "vitest";
import { sourceLabel, vatNotices } from "./vat-late";

const invoice = {
  id: "inv",
  number: "INV-1",
  date: "2026-09-11",
  party: "Test",
  amount_ex: "1000",
  vat: "150",
  credit: false,
  supply_field: "1",
  tax_field: "4",
  source_id: "earlier",
  source_from: "2026-09-01",
  source_to: "2026-10-31",
  target_id: "next",
};

it("links the signed VAT notice to the worksheet that will include the items", () => {
  const notices = vatNotices([
    invoice,
    { ...invoice, id: "cn", credit: true, vat: "-30", supply_field: null, tax_field: "18" },
  ]);
  expect(notices[0].text).toContain("1 invoice and 1 credit note are dated");
  expect(notices[0].text).toContain("120.00");
  expect(notices[0].href).toBe("/vat201?record=next");
  expect(vatNotices([{ ...invoice, target_id: null }])[0].href).toBe("/vat201?record=earlier");
  expect(vatNotices([])).toEqual([]);
});

it("names the original VAT period even across a year boundary", () => {
  expect(sourceLabel("2026-09-01", "2026-10-31")).toBe("Sep–Oct 2026");
  expect(sourceLabel("2026-12-01", "2027-01-31")).toBe("Dec 2026–Jan 2027");
});

it("keeps equal recurring amounts in separate returns independently dismissible", () => {
  const notices = vatNotices([
    invoice,
    {
      ...invoice,
      id: "jan",
      number: "INV-2",
      date: "2027-01-11",
      source_id: "jan-feb",
      source_from: "2027-01-01",
      source_to: "2027-02-28",
      target_id: null,
    },
  ]);
  expect(notices[0].text).toContain("Sep–Oct 2026");
  expect(notices[1].text).toContain("Jan–Feb 2027");
  expect(notices[1].href).toBe("/vat201?record=jan-feb");
  const grouped = vatNotices([
    invoice,
    {
      ...invoice,
      id: "jul",
      source_id: "jul-aug",
      source_from: "2026-07-01",
      source_to: "2026-08-31",
    },
  ]);
  expect(grouped).toHaveLength(1);
  expect(grouped[0].text).toContain("VAT periods that are already locked");
  expect(grouped[0].text).toContain("300.00");
});
