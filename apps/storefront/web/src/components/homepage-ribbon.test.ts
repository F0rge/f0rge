import { describe, expect, it } from "vitest";
import { filmChapter, homepageFilm } from "./homepage-film";

describe("homepage film", () => {
  const skus = ["P62698PC2", "P62663", "P62727PC4", "P62668X2", "P62683PC2", "P62686PC4"];
  const catalogue = skus.map((sku) => ({
    sku, name: sku, href: "/product/group?variant=" + sku,
    room: { src: "/room.webp", alt: "" }, studio: { src: "/studio.webp", alt: "" },
  }));

  it("uses the photographed variants and their live links in film order", () => {
    const film = homepageFilm([...catalogue].reverse());
    expect(film?.map(({ href }) => href)).toEqual(catalogue.map(({ href }) => href));
    expect(film?.map(({ start }) => start)).toEqual([0, 6, 10, 14, 20, 26]);
  });

  it("omits the ribbon when a photographed SKU is missing, even with another finish", () => {
    expect(homepageFilm([])).toBeNull();
    expect(homepageFilm([...catalogue.slice(0, 5), { ...catalogue[5], sku: "other" }])).toBeNull();
  });

  it("follows the frame at each cut, including seeks and the loop", () => {
    const frames = [0, 143, 144, 239, 240, 335, 336, 479, 480, 623, 624, 719, 0];
    expect(frames.map((frame) => filmChapter(frame / 24))).toEqual([0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 0]);
  });
});
