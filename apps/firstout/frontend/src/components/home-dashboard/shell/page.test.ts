import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";
import { DEFAULT_RUNNING_LOW, type HomeLayout } from "../contract";
import { HomeDashboard } from ".";

const staff = vi.hoisted(() => ({ user: { id: "u", role: "owner", team: { id: "t" }, permissions: [] as string[] } }));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user: staff.user }) }));
vi.mock("next/navigation", () => ({ useRouter: () => ({ push() {}, replace() {} }), usePathname: () => "/", useSearchParams: () => new URLSearchParams() }));

const OWNER = ["users.manage", "books.mutate", "catalogue.mutate", "po.raise", "stock.cost.view", "till.sell", "stock.receive"];
const TILL = ["till.sell", "till.discount", "sales.returns", "sales.laybys", "sales.quotes", "sales.orders", "sales.deliveries", "sales.customers"];

function render(role: string, permissions: string[], layout?: HomeLayout | "failed") {
  staff.user = { ...staff.user, role, permissions };
  const client = createQueryClient();
  if (layout === "failed") client.getQueryCache().build(client, { queryKey: ["home-layout"] }).setState({ status: "error", error: new Error("down") });
  else if (layout) client.setQueryData(["home-layout"], layout);
  try {
    return renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(HomeDashboard)));
  } finally { client.clear(); }
}
const titles = (html: string) => [...html.matchAll(/<h2 id="home-t-([a-z-]+)"/g)].map((m) => m[1]);

describe("the Home page", () => {
  it("shows a skeleton of the grid, not the default page, while the saved page loads", () => {
    const html = render("owner", OWNER);
    expect(html).toContain("Loading your home page");
    expect(titles(html)).toEqual([]);
    expect(html).not.toContain("Customise");
  });

  it("draws the saved page, and the default one while nothing is saved", () => {
    const saved = render("owner", OWNER, { widgets: [{ key: "cash", size: "m" }, { key: "orders", size: "s" }], running_low: DEFAULT_RUNNING_LOW });
    expect(titles(saved)).toEqual(["cash", "orders"]);
    expect(saved).toContain("Customise");
    expect(saved).not.toContain("Period and location");
    const fresh = render("owner", OWNER, { widgets: null, running_low: DEFAULT_RUNNING_LOW });
    expect(titles(fresh)).toEqual(["to-order", "running-low", "sales", "arriving", "owed", "best-sellers", "categories"]);
    expect(fresh).toContain("Period and location");
  });

  it("leaves out widgets a till user may not see, and the period controls with them", () => {
    const html = render("till", TILL, { widgets: [{ key: "sales", size: "l" }, { key: "to-order", size: "m" }, { key: "owed", size: "m" }], running_low: DEFAULT_RUNNING_LOW });
    expect(titles(html)).toEqual(["to-order"]);
    expect(html).not.toContain("Period and location");
    expect(titles(render("till", TILL, { widgets: null, running_low: DEFAULT_RUNNING_LOW }))).toEqual(["to-order", "running-low", "arriving", "orders"]);
  });

  it("shows the default page and says so when the saved page cannot load, and offers no arranging", () => {
    const html = render("owner", OWNER, "failed");
    expect(html).toContain("Couldn’t load your page.");
    expect(html).toContain("Try again");
    expect(titles(html)).toEqual(["to-order", "running-low", "sales", "arriving", "owed", "best-sellers", "categories"]);
    expect(html).not.toContain("Customise");
    expect(html).not.toContain("More for");
  });
});
