import { describe, expect, it } from "vitest";
import { filmShot, productFilm } from "./product-films";

describe("product films", () => {
  const images = ["front", "angle", "detail", "room"];

  it.each([
    ["P62698PC2", "hamilton"],
    ["P62683PC2", "parks"],
    ["P62668X2", "maya"],
    ["P20254PC6", "delphine"],
  ])("matches the exact photographed SKU %s", (sku, name) => {
    const film = productFilm(sku, images);
    expect(film?.src).toBe(`/films/${name}.mp4`);
    expect(film?.tiles).toEqual([0, 1, 2].map((i) => `/films/${name}-${i}.webp`));
    expect(film?.focus).toHaveLength(8);
    expect(productFilm(sku, images.slice(0, 3))).toBeUndefined();
    expect(productFilm(sku + "-other", images)).toBeUndefined();
  });

  it("keeps ordinary galleries when a product has no SKU", () => {
    expect(productFilm(null, images)).toBeUndefined();
    expect(productFilm(undefined, images)).toBeUndefined();
  });

  it("follows each cut and the loop, independent of how often the browser paints", () => {
    const frames = [0, 27, 28, 55, 56, 77, 101, 116, 117, 137, 149, 173, 0];
    expect(frames.map((frame) => filmShot(Number((frame / 24).toFixed(6))))).toEqual([0, 0, 1, 1, 2, 3, 4, 4, 5, 6, 7, 7, 0]);
  });
});
