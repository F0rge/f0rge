import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import type { HeldSale } from "@/lib/api";
import { HeldSalesWorkspace } from "./held-sales-workspace";

const sale = (id: string, reference: string): HeldSale => ({
  id, reference, location_id: "showroom", customer_id: "customer", customer_name: "Example",
  held_by_name: "Staff", held_at: "2026-11-19T16:00:00Z", expires_at: "2999-01-01T00:00:00Z",
  version: 1, note: null, estimated_total_inc_vat: "115.00", pick_id: null, linked_pick_ids: {},
  note_printed: null, note_internal: null, sales_staff_id: null, quote_id: null, lines: [],
});

// Carbon keeps a closed Modal in the DOM (and on screen while it fades out), so its text must never
// fall back to an empty prompt's "0 selected" wording.
it("never renders a zero-count delete prompt while the delete modal is closed", () => {
  const html = renderToStaticMarkup(createElement(HeldSalesWorkspace, {
    locationId: "showroom", showroom: "Showroom", focusId: "", busy: false,
    list: { sales: [sale("a", "HS-1"), sale("b", "HS-2")], error: undefined, loading: false, refresh: () => {} },
    onBusy: () => {}, onResume: () => {}, onNotice: () => {},
  }));
  expect(html).toContain("Delete permanently");
  expect(html).not.toMatch(/Delete 0 |deletes the 0 /);
});
