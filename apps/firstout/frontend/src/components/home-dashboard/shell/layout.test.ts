import { describe, expect, it } from "vitest";

import type { Size, WidgetKey } from "../contract";
import { APPROVED, clean, defaultPage, merge, resolve } from "./layout";
import { holes, pack, type Item } from "./pack";

/** The library as the server allows it (BUILD.md): sales need Home performance, money needs books.mutate. */
const SALES: WidgetKey[] = ["sales", "categories", "locations", "best-sellers"];
const MONEY: WidgetKey[] = ["owed", "bills", "cash"];
const ALL = (["to-order", "running-low", "arriving", ...SALES, "orders", "stock-age", ...MONEY] as WidgetKey[])
  .map((key) => ({ key, sizes: (key === "categories" || key === "locations" ? ["m"] : ["s", "m", "l"]) as Size[], size: (key === "sales" ? "l" : "m") as Size }));
function role(...permissions: string[]) {
  const sales = ["books.mutate", "catalogue.mutate", "po.raise"].some((p) => permissions.includes(p));
  const books = permissions.includes("books.mutate");
  return ALL.filter((d) => (SALES.includes(d.key) ? sales : MONEY.includes(d.key) ? books : true));
}
const owner = role("books.mutate", "catalogue.mutate", "po.raise");
const books = role("books.mutate", "books.journals", "stock.cost.view");
const buyer = role("catalogue.mutate", "po.raise", "stock.cost.view");
const till = role("till.sell", "sales.orders");
const warehouse = role("stock.receive", "stock.transfer");
const keys = (items: Item[]) => items.map((i) => i.key);
const gapless = (items: Item[]) => holes(pack(items, "wide"), "wide").length === 0;

describe("the default page per role", () => {
  it("is the approved page for the owner and books", () => {
    expect(defaultPage(owner)).toEqual(APPROVED);
    expect(defaultPage(books)).toEqual(APPROVED);
    expect(gapless(APPROVED)).toBe(true);
  });

  it("leaves out what a role may not see and fills the gap", () => {
    expect(keys(defaultPage(till))).toEqual(["to-order", "running-low", "arriving", "orders"]);
    expect(keys(defaultPage(warehouse))).toEqual(["to-order", "running-low", "arriving", "orders"]);
    expect(keys(defaultPage(buyer))).toEqual(["to-order", "running-low", "sales", "arriving", "best-sellers", "categories", "orders"]);
    for (const defs of [till, warehouse, buyer]) expect(gapless(defaultPage(defs))).toBe(true);
  });

  it("widens the last card when there is nothing left to fill the row with", () => {
    expect(defaultPage(ALL.filter((d) => d.key === "to-order" || d.key === "arriving" || d.key === "running-low"))).toEqual([
      { key: "to-order", size: "m" }, { key: "running-low", size: "m" }, { key: "arriving", size: "l" },
    ]);
  });
});

describe("the saved page", () => {
  it("is the default while nothing is saved", () => {
    expect(resolve(null, ALL, till)).toEqual({ kept: null, shown: defaultPage(till) });
  });

  it("keeps known widgets once, at a size they allow", () => {
    const saved = [{ key: "cash", size: "l" }, { key: "gone", size: "m" }, { key: "cash", size: "s" }, { key: "categories", size: "s" }] as Item[];
    expect(clean(saved, ALL)).toEqual([{ key: "cash", size: "l" }, { key: "categories", size: "m" }]);
  });

  it("keeps widgets a person may no longer see, without drawing them or letting them block arranging", () => {
    const saved: Item[] = [{ key: "sales", size: "l" }, { key: "to-order", size: "m" }, { key: "owed", size: "m" }, { key: "arriving", size: "m" }];
    const { kept, shown } = resolve(saved, ALL, till);
    expect(kept).toEqual(saved);
    expect(keys(shown)).toEqual(["to-order", "arriving"]);
    // Drawn as if the hidden ones were not there: the two sit side by side.
    expect([...pack(shown, "wide").values()].map(({ c, r }) => [c, r])).toEqual([[0, 0], [6, 0]]);
    // Moved, removed and added: the hidden ones keep their places.
    expect(keys(merge(kept, shown, [shown[1], shown[0]]))).toEqual(["sales", "arriving", "owed", "to-order"]);
    expect(keys(merge(kept, shown, [shown[1]]))).toEqual(["sales", "arriving", "owed"]);
    expect(keys(merge(kept, shown, [...shown, { key: "orders", size: "m" }]))).toEqual(["sales", "to-order", "owed", "arriving", "orders"]);
    // The permission comes back: so do they.
    expect(keys(resolve(merge(kept, shown, [shown[1]]), ALL, owner).shown)).toEqual(["sales", "arriving", "owed"]);
  });

  it("saves the shown page as it is when it was the default", () => {
    const { kept, shown } = resolve(null, ALL, till);
    expect(merge(kept, shown, shown.slice(1))).toEqual(shown.slice(1));
  });
});
