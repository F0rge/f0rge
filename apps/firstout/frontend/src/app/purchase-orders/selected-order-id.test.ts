import { expect, it } from "vitest";

import { selectedOrderId } from "./selected-order-id";

it("shows ?record= while the table loads, and waits (skeleton) without one", () => {
  expect(selectedOrderId(undefined, "po-2")).toBe("po-2");
  expect(selectedOrderId(undefined, null)).toBeUndefined();
});

it("keeps ?record= on the page, else falls to the page's first order", () => {
  expect(selectedOrderId(["po-1", "po-2"], "po-2")).toBe("po-2");
  expect(selectedOrderId(["po-1", "po-3"], "po-2")).toBe("po-1");
  expect(selectedOrderId(["po-1", "po-3"], null)).toBe("po-1");
});

it("an empty or failed page selects nothing: the prompt, never a skeleton", () => {
  expect(selectedOrderId([], "po-2")).toBeNull();
  expect(selectedOrderId([], null)).toBeNull();
});
