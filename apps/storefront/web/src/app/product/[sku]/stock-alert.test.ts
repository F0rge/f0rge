import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { StockAlert } from "./stock-alert";

const auth = vi.hoisted(() => ({
  isLoaded: true,
  user: { id: "user_fixture", primaryEmailAddress: { emailAddress: "shopper@example.test" } },
}));
vi.mock("@clerk/nextjs", () => ({ useUser: () => auth }));

const render = () => renderToStaticMarkup(createElement(StockAlert, {
  variant: { id: "variant_chair", sku: "CHAIR" }, productTitle: "Chair", clerkConfigured: true, availability: "Out of stock",
}));

describe("stock alert account states", () => {
  it("uses the signed-in account email without requiring email entry", () => {
    const markup = render();
    expect(markup).toContain("shopper@example.test");
    expect(markup).toContain("Email me when available");
    expect(markup).not.toContain('type="email"');
  });
  it("waits for account discovery before exposing a guest or account form", () => {
    auth.isLoaded = false;
    try {
      const markup = render();
      expect(markup).toContain("Loading stock alerts");
      expect(markup).not.toContain("<form");
    } finally { auth.isLoaded = true; }
  });
});
