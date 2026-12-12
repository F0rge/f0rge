import { describe, expect, it } from "vitest";
import { chapterAt } from "./sections";
import { products } from "./products";

describe.each(Object.values(products))("$name scroll positions", ({ sections }) => {
  const at = (position: number) => chapterAt(position, sections.length);

  it("holds the exploded views at each stop and assembles at the seams in either direction", () => {
    sections.forEach((_, index) => {
      expect(at(index)).toEqual({ index, joined: 0 });
      expect(at(index + 0.49)).toEqual({ index, joined: 1 });
      expect(at(index - 0.49).joined).toBe(index === 0 ? 0 : 1);
      expect(at(index + 0.32).joined).toBeGreaterThan(at(index + 0.2).joined);
    });
  });
  it("bounds overscroll and leaves the finale in place while scrolling out", () => {
    expect(at(-10)).toEqual(at(0));
    expect(at(sections.length - .5).index).toBe(sections.length);
    expect(at(30)).toEqual(at(sections.length));
  });
});
