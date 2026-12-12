import type { FeaturedPiece } from "./homepage-hero";

// Afterlight is a single edit. Its chapter order is independent of the gallery.
const chapters = [
  { start: 0, sku: "P62698PC2" }, // Hamilton
  { start: 6, sku: "P62663" }, // Zoe
  { start: 10, sku: "P62727PC4" }, // Davis
  { start: 14, sku: "P62668X2" }, // Maya
  { start: 20, sku: "P62683PC2" }, // Parks
  { start: 26, sku: "P62686PC4" }, // Simone, Antique Gold
];

export function filmChapter(seconds: number) {
  return chapters.findLastIndex(({ start }) => seconds >= start);
}

export function homepageFilm(pieces: FeaturedPiece[]) {
  const film = [];
  for (const { sku, start } of chapters) {
    const piece = pieces.find((item) => item.sku === sku);
    // Dropping one missing chapter would associate its footage with the wrong SKU.
    if (!piece) return null;
    film.push({ ...piece, start });
  }
  return film;
}
