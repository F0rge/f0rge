// Match the filmed finish only. The fourth gallery image is its room photograph.
const films = [
  { sku: "P62698PC2", name: "Hamilton", tint: "#a47d4c", poster: 2, focus: [46, 60, 54, 51, 54, 46, 54, 54] },
  { sku: "P62683PC2", name: "Parks", tint: "#86694e", poster: 2, focus: [47, 44, 43, 59, 48, 62, 50, 59] },
  { sku: "P62668X2", name: "Maya", tint: "#8f7565", poster: 1, focus: [46, 41, 52, 48, 57, 58, 51, 55] },
  { sku: "P20254PC6", name: "Delphine", tint: "#877562", poster: 0, focus: [51, 50, 71, 46, 48, 20, 57, 79] },
].map((film) => {
  const base = "/films/" + film.name.toLowerCase();
  return { ...film, src: base + ".mp4", tiles: [0, 1, 2].map((index) => base + "-" + index + ".webp") };
});

export type Film = (typeof films)[number];

export function productFilm(sku: string | null | undefined, images: string[]) {
  return images[3] ? films.find((film) => film.sku === sku) : undefined;
}

// The eight edits share a 174-frame timeline. Follow media time even after
// buffering, tab suspension or looping so the live window moves on the cut.
const cuts = [0, 28, 56, 77, 101, 117, 137, 149];
export function filmShot(seconds: number) {
  const frame = Math.round(seconds * 24);
  return cuts.findLastIndex((start) => frame >= start);
}
