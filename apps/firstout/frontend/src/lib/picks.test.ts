import { describe, expect, it } from "vitest";

import { normalizePreview, onHandFromPreview, qtyMapFromPreview } from "./picks";

// The shape POST /picks/preview returns (PickPreviewResponse with PickLineResponse lines).
function previewResponse(qtyShort: [number, number]) {
  return {
    kit_sku_id: "kit-1",
    kit_qty: 2,
    needs_confirm: false,
    lines: [
      {
        sku_id: "leg", sku_our_ref: "LEG-1", sku_name: "Leg", qty_needed: 8, qty_allocated: 8 - qtyShort[0], qty_short: qtyShort[0],
        allocations: [{ location_id: "kv", location_name: "Kramerville", qty: 8 - qtyShort[0], on_hand: "6.0000" }],
      },
      {
        sku_id: "top", sku_our_ref: "TOP-1", sku_name: "Top", qty_needed: 2, qty_allocated: 2 - qtyShort[1], qty_short: qtyShort[1],
        allocations: [
          { location_id: "kv", location_name: "Kramerville", qty: 1, on_hand: 1 },
          { location_id: "bv", location_name: "Bedfordview", qty: 1 - qtyShort[1], on_hand: 1 - qtyShort[1] },
        ],
      },
    ],
  };
}

describe("pick preview", () => {
  it("is short when any line is short (the response has no top-level flag)", () => {
    expect(normalizePreview(previewResponse([2, 0])).qty_short).toBe(true);
    expect(normalizePreview(previewResponse([0, 1])).qty_short).toBe(true);
    expect(normalizePreview(previewResponse([0, 0])).qty_short).toBe(false);
  });

  it("reads the kit and each line's allocations as locations", () => {
    const preview = normalizePreview(previewResponse([2, 0]));
    expect([preview.sku_id, preview.qty, preview.needs_confirm]).toEqual(["kit-1", 2, false]);
    expect(preview.lines[0]).toEqual({
      sku_id: "leg", sku_our_ref: "LEG-1", sku_name: "Leg", qty_needed: 8, qty_short: 2,
      locations: [{ location_id: "kv", location_name: "Kramerville", on_hand: 6, suggested_qty: 6 }],
    });
    // What the pick page builds from it.
    expect(qtyMapFromPreview(preview)).toEqual({ leg: { kv: 6 }, top: { kv: 1, bv: 1 } });
    expect(onHandFromPreview(preview)).toEqual({ leg: { kv: 6 }, top: { kv: 1, bv: 1 } });
  });
});
