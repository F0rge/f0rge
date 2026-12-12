import { describe, expect, it } from "vitest";
import { follow, tiles } from "./scrub";
import { products } from "./products";

describe.each(Object.values(products))("$name scrubbing", (product) => {
  const { media, sections, sheets } = product;
  const last = sheets * 12 - 1;
  const lastSheet = sheets - 1;
  const sample = (index: number, frame: number, near: number) => tiles(product, index, frame / last, near);

  it("uses at most three sheets including the adjoining assembled pose", () => {
    for (let frame = 0; frame <= last; frame++) {
      const current = sample(1, frame, 2);
      expect(current.frame).toBe(frame);
      expect(current.urls[0]).toBe(media + "/" + sections[1].id + "-" + Math.floor(frame / 12) + ".webp");
      expect(current.urls.length).toBeLessThanOrEqual(3);
    }
    expect(sample(0, 11.5, 1).next).toBe(media + "/" + sections[0].id + "-1.webp");
    expect(sample(0, 11.5, 1).frame).toBe(11.5);
    expect(sample(1, last, 0).urls).toContain(media + "/" + sections[0].id + "-" + lastSheet + ".webp");
    expect(sample(1, last, 2).urls).toContain(media + "/" + sections[2].id + "-" + lastSheet + ".webp");
    expect(sample(0, 0, -1).urls).toHaveLength(2);
    expect(sample(sections.length - 1, last, sections.length).urls).toHaveLength(2);
  });
});

it("tracks elapsed time, reverses immediately, and skips distant chapters", () => {
  const halfway = follow(0, .4, 8);
  expect(follow(halfway, .4, 8)).toBeCloseTo(follow(0, .4, 16));
  expect(follow(halfway, 0, 8)).toBeLessThan(halfway);
  expect(follow(.4501, .45, 8)).toBe(.45);
  expect(follow(0, 4, 8)).toBe(4);
});
