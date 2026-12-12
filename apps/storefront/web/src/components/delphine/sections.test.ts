import { describe, expect, it } from "vitest";
import { chapterAt, sections } from "./sections";

describe("Delphine scroll positions", () => {
  it("holds the exploded views at each stop and assembles at the seams in either direction", () => {
    sections.forEach((_, index) => {
      expect(chapterAt(index)).toEqual({ index, joined: 0 });
      expect(chapterAt(index + 0.49)).toEqual({ index, joined: 1 });
      expect(chapterAt(index - 0.49).joined).toBe(index === 0 ? 0 : 1);
      expect(chapterAt(index + 0.32).joined).toBeGreaterThan(chapterAt(index + 0.2).joined);
    });
  });
  it("bounds overscroll and leaves the finale in place while scrolling out", () => {
    expect(chapterAt(-10)).toEqual(chapterAt(0));
    expect(chapterAt(5.5).index).toBe(6);
    expect(chapterAt(30)).toEqual(chapterAt(6));
  });
});
