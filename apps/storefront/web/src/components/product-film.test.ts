import { describe, expect, it } from "vitest";
import { productFilm } from "./product-films";

describe("product films", () => {
  const images = ["front", "angle", "detail", "room"];
  const original = [
    ["P62683PC2", "parks"],
    ["P62668X2", "maya"],
  ];
  const tenSecond = [
    ["P20254PC6", "delphine"],
    ["P36410PC2", "eva"],
    ["P62686PC4", "simone-antique"],
    ["P62687PC4", "simone-graphite"],
    ["P62698PC2", "hamilton"],
    ["P62699PC3", "hayden"],
    ["P61601", "chela-round"],
    ["P61602", "chela-rect"],
    ["P35043PC2", "glass-top"],
    ["P61399", "saturn"],
    ["P62721PC2", "cassia"],
    ["P35067", "chrome"],
  ];

  it.each([...original, ...tenSecond])("matches the exact photographed SKU %s", (sku, name) => {
    const film = productFilm(sku, images);
    expect(film?.src).toBe(`/films/${name}.mp4`);
    expect(film?.tiles).toEqual([0, 1, 2].map((i) => `/films/${name}-${i}.webp`));
    expect(film?.focus).toHaveLength(8);
    expect(film?.tiles[film.poster]).toBeDefined();
    expect(productFilm(sku, images.slice(0, 3))).toBeUndefined();
    expect(productFilm(sku + "-other", images)).toBeUndefined();
  });

  it("keeps ordinary galleries for unfilmed finishes and missing SKUs", () => {
    for (const sku of [null, undefined, "P20301PC3", "P60867PC2", "P20307PC3", "P20302PC3",
      "P20328", "P20326", "P20329", "P20327", "P20331PC6"]) {
      expect(productFilm(sku, images)).toBeUndefined();
    }
  });

  it.each(original)("keeps the original source and cut timing for %s", (sku) => {
    const film = productFilm(sku, images)!;
    expect(film.mobileSrc).toBeUndefined();
    const frames = [0, 27, 28, 55, 56, 77, 101, 116, 117, 137, 149, 173, 0];
    expect(frames.map((frame) => film.shotAt(Number((frame / 24).toFixed(6))))).toEqual([0, 0, 1, 1, 2, 3, 4, 4, 5, 6, 7, 7, 0]);
  });

  it.each(tenSecond)("uses the correct mobile encode and ten-second cuts for %s", (sku, name) => {
    const film = productFilm(sku, images)!;
    expect(film.mobileSrc).toBe(`/films/${name}-mobile.mp4`);
    const frames = [0, 35, 36, 71, 72, 100, 132, 153, 154, 180, 198, 239, 0];
    expect(frames.map((frame) => film.shotAt(Number((frame / 24).toFixed(6))))).toEqual([0, 0, 1, 1, 2, 3, 4, 4, 5, 6, 7, 7, 0]);
  });
});
