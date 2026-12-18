import { afterEach, describe, expect, it, vi } from "vitest";

import type { SalePricePreview, SkuOption } from "@/lib/api";

import { useDocumentAction } from "./document-page";
import { useSaleDraft } from "./use-sale-draft";

// Firstout has no DOM test environment, so these hooks run on the few lines of React they use.
const react = vi.hoisted(() => {
  type Cell = { value?: unknown; deps?: readonly unknown[]; cleanup?: void | (() => void) };
  const cells: Cell[] = [];
  let index = 0, dirty = false, effects: (() => void)[] = [];
  const next = () => (cells[index++] ??= {});
  const changed = (cell: Cell, deps: readonly unknown[]) =>
    !cell.deps || deps.some((dep, i) => !Object.is(dep, cell.deps?.[i]));
  const memo = (make: () => unknown, deps: readonly unknown[]) => {
    const cell = next();
    if (changed(cell, deps)) Object.assign(cell, { value: make(), deps });
    return cell.value;
  };
  return {
    useState: (initial: unknown) => {
      const cell = next();
      if (!("value" in cell)) cell.value = typeof initial === "function" ? initial() : initial;
      return [cell.value, (to: unknown) => {
        const value = typeof to === "function" ? to(cell.value) : to;
        if (!Object.is(value, cell.value)) dirty = true;
        cell.value = value;
      }];
    },
    useMemo: memo,
    useCallback: (fn: unknown, deps: readonly unknown[]) => memo(() => fn, deps),
    useEffect: (run: () => void | (() => void), deps: readonly unknown[]) => {
      const cell = next();
      if (!changed(cell, deps)) return;
      cell.deps = deps;
      effects.push(() => { cell.cleanup?.(); cell.cleanup = run(); });
    },
    /** Render until nothing changes, running effects after each pass. */
    render: <T,>(hook: () => T): T => {
      for (;;) {
        index = 0; dirty = false;
        const result = hook(), due = effects;
        effects = [];
        due.forEach((effect) => effect());
        if (!dirty) return result;
      }
    },
    reset: () => { cells.length = 0; effects = []; },
  };
});
vi.mock("react", async (original) => ({
  ...(await original<object>()),
  useState: react.useState, useMemo: react.useMemo, useCallback: react.useCallback, useEffect: react.useEffect,
}));
const user = vi.hoisted(() => ({ permissions: ["till.discount"] }));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ user }) }));
afterEach(react.reset);

/** A promise the test settles by hand. */
function deferred<T>() {
  let resolve!: (value: T) => void, reject!: (error: unknown) => void;
  const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
}
const settled = () => new Promise((resolve) => setTimeout(resolve));

describe("useDocumentAction", () => {
  const setError = vi.fn();
  const action = () => react.render(() => useDocumentAction(setError));
  afterEach(() => setError.mockReset());

  it("is busy until the write settles, and clears the last error first", async () => {
    const write = deferred<void>();
    const done = action().run("Failed to save.", () => write.promise);
    expect(action().busy).toBe(true);
    expect(setError.mock.calls).toEqual([[null]]);
    write.resolve();
    expect(await done).toBe(true);
    expect(action().busy).toBe(false);
  });

  it("shows the failure's message, or the fallback, and lets the page add to it", async () => {
    const onError = vi.fn(() => setError("from the page"));
    expect(await action().run("Failed to save.", async () => { throw new Error("Locked period."); }, { onError })).toBe(false);
    expect(setError.mock.calls).toEqual([[null], ["Locked period."], ["from the page"]]);
    expect(await action().run("Failed to save.", () => Promise.reject("no error object"))).toBe(false);
    expect(setError).toHaveBeenLastCalledWith("Failed to save.");
    expect(action().busy).toBe(false);
  });

  it("throws on to a confirmation dialog instead of using the page's notice", async () => {
    const refused = new Error("Refused.");
    await expect(action().run(null, () => Promise.reject(refused))).rejects.toBe(refused);
    expect(setError.mock.calls).toEqual([[null]]);
    expect(action().busy).toBe(false);
  });

  it("stays busy after a success that leaves the page, not after a failure", async () => {
    await action().run("Failed.", () => Promise.reject(new Error("No.")), { leaves: true });
    expect(action().busy).toBe(false);
    await action().run("Failed.", async () => {}, { leaves: true });
    expect(action().busy).toBe(true);
  });
});

describe("useSaleDraft", () => {
  const sku = (id: string, extra = {}) =>
    ({ id, name: id, our_ref: id, is_archived: false, is_sellable: true, retail_ex_vat: "100.00", ...extra }) as unknown as SkuOption;
  const chair = sku("chair"), table = sku("table");
  const reference = {
    skus: [chair, table, sku("gone", { is_archived: true }), sku("part", { is_sellable: false })],
    customers: [{ id: "c1", name: "Thandi", price_classification: "Retail" }] as never[],
    priceLists: [],
  };
  const toLines = (cart: { sku: { id: string }; qty: number }[]) => cart.map((line) => ({ sku_id: line.sku.id, qty: line.qty }));
  const prices = (total: string) => ({ total_inc_vat: total, lines: [] }) as unknown as SalePricePreview;

  function draft(options: { readOnly?: boolean; customerId?: string } = {}) {
    const asked: { payload: unknown; signal: AbortSignal; answer: ReturnType<typeof deferred<SalePricePreview>> }[] = [];
    const previewPrices = (payload: unknown, signal: AbortSignal) => {
      const answer = deferred<SalePricePreview>();
      asked.push({ payload, signal, answer });
      return answer.promise;
    };
    const onEdit = vi.fn();
    const sale = { previewPrices, quoteChanged: () => { sale.previewPrices = (payload, signal) => previewPrices(payload, signal); } };
    const render = () => react.render(() => useSaleDraft({
      reference, toLines, onEdit, previewPrices: sale.previewPrices, pricingFailure: "Could not check the prices.", readOnly: options.readOnly,
      initial: () => ({ customerId: options.customerId ?? "c1", cart: [], salesStaffId: "s1", notePrinted: "", noteInternal: "" }),
    }));
    return { asked, onEdit, render, sale };
  }

  it("offers what can be sold, and what this person may do", () => {
    const { editor } = draft().render();
    expect(editor.products).toEqual([chair, table]);
    expect(editor).toMatchObject({ canDiscount: true, canBreakBatches: false, salesStaffId: "s1", qty: 1, skuId: "" });
  });

  it("asks the server for prices only with a customer and a line", () => {
    const { asked, render } = draft({ customerId: "" });
    render().editor.onAdd(chair, 2);
    render();
    expect(asked).toHaveLength(0);
    render().editor.onCustomerChange("c1");
    expect(render().editor.selectedCustomer).toMatchObject({ name: "Thandi" });
    expect(asked.map(({ payload }) => payload)).toEqual([{ customer_id: "c1", lines: [{ sku_id: "chair", qty: 2 }] }]);
  });

  it("shows the prices of the cart on screen, never those of an earlier one", async () => {
    const { asked, render } = draft();
    render().editor.onAdd(chair, 1);
    render();
    render().editor.onAdd(chair, 2);
    expect(render().lines).toEqual([{ sku_id: "chair", qty: 3 }]);
    expect(asked[0].signal.aborted).toBe(true);
    asked[1].answer.resolve(prices("300"));
    asked[0].answer.resolve(prices("100"));
    await settled();
    expect(render().editor.preview?.total_inc_vat).toBe("300");
    render().editor.onUpdateLine("chair", { qty: 4 });
    expect(render().editor.preview).toBeUndefined();
  });

  it("says why pricing failed and asks again on request", async () => {
    const { asked, render } = draft();
    render().editor.onAdd(chair, 1);
    render();
    asked[0].answer.reject(new Error("Pricing is down."));
    await settled();
    expect(render().editor.pricingError).toBe("Pricing is down.");
    render().editor.onRetryPricing();
    expect(render().editor.pricingError).toBeUndefined();
    asked[1].answer.reject("no error object");
    await settled();
    expect(render().editor.pricingError).toBe("Could not check the prices.");
  });

  it("prices a saved quote again when the quote changes, and keeps the old prices up meanwhile", async () => {
    const { asked, render, sale } = draft();
    render().editor.onAdd(chair, 1);
    render();
    asked[0].answer.resolve(prices("115"));
    await settled();
    sale.quoteChanged();
    expect(render().editor.preview?.total_inc_vat).toBe("115");
    expect(asked).toHaveLength(2);
  });

  it("reports edits to the document, not to the product finder", () => {
    const { onEdit, render } = draft();
    const { editor } = render();
    editor.onSkuIdChange("chair");
    editor.onQtyChange(3);
    expect(onEdit).not.toHaveBeenCalled();
    editor.onAdd(chair, 1);
    editor.onUpdateLine("chair", { discountPercent: 5 });
    editor.onNotePrintedChange("Thank you");
    editor.onNoteInternalChange("Call first");
    editor.onSalesStaffChange("s2");
    editor.onCustomerChange("c1");
    expect(onEdit).toHaveBeenCalledTimes(6);
    expect(render().editor).toMatchObject({ notePrinted: "Thank you", noteInternal: "Call first", salesStaffId: "s2" });
    render().editor.onRemoveLine("chair");
    expect(render().lines).toEqual([]);
  });

  it("adds nothing to a read-only document", () => {
    const { onEdit, render } = draft({ readOnly: true });
    expect(render().editor.onAdd(chair, 1)).toBe(false);
    expect(render().lines).toEqual([]);
    expect(onEdit).not.toHaveBeenCalled();
  });
});
