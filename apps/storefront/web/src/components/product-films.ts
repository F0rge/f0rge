// Follow the displayed 24 fps frame through buffering, tab suspension and looping.
function timeline(cuts: number[]) {
  return (seconds: number) => {
    const frame = Math.round(seconds * 24);
    return cuts.findLastIndex((start) => frame >= start);
  };
}

const originalCut = timeline([0, 28, 56, 77, 101, 117, 137, 149]);
const tenSecondCut = timeline([0, 36, 72, 100, 132, 154, 180, 198]);

// Match the filmed finish only. The fourth gallery image is its room photograph.
const films = [
  { sku: "P62683PC2", name: "Parks", original: true, tint: "#86694e", poster: 2, focus: [47, 44, 43, 59, 48, 62, 50, 59] },
  { sku: "P62668X2", name: "Maya", original: true, tint: "#8f7565", poster: 1, focus: [46, 41, 52, 48, 57, 58, 51, 55] },
  { sku: "P20254PC6", name: "Delphine", tint: "#877562", poster: 0, focus: [51, 50, 71, 46, 48, 20, 57, 79] },
  { sku: "P36410PC2", name: "Eva", tint: "#8f8b87", poster: 1, focus: [78, 42, 69, 55, 47, 51, 49, 54] },
  { sku: "P62686PC4", name: "Simone", key: "simone-antique", finish: "Antique Gold", tint: "#a58b5e", poster: 2, focus: [36, 46, 52, 51, 44, 59, 39, 50] },
  { sku: "P62687PC4", name: "Simone", key: "simone-graphite", finish: "Graphite Grey", tint: "#666362", poster: 2, focus: [65, 48, 48, 50, 60, 37, 61, 51] },
  { sku: "P62698PC2", name: "Hamilton", tint: "#a47d4c", poster: 2, focus: [46, 60, 54, 51, 54, 46, 54, 54] },
  { sku: "P62699PC3", name: "Hayden", tint: "#777066", poster: 0, focus: [43, 48, 47, 46, 51, 57, 46, 49] },
  { sku: "P61601", name: "Chela", key: "chela-round", tint: "#a37b44", poster: 1, focus: [43, 36, 61, 48, 46, 50, 54, 50] },
  { sku: "P61602", name: "Chela", key: "chela-rect", tint: "#a37b44", poster: 2, focus: [50, 47, 44, 58, 50, 53, 63, 59] },
  { sku: "P35043PC2", name: "Glass-Top", tint: "#7a8b86", poster: 1, focus: [49, 40, 52, 68, 46, 61, 47, 70] },
  { sku: "P61399", name: "Saturn", tint: "#87837c", poster: 0, focus: [50, 45, 52, 49, 57, 67, 48, 50] },
  { sku: "P62721PC2", name: "Cassia", tint: "#9b7c49", poster: 2, focus: [49, 51, 53, 56, 31, 20, 65, 66] },
  { sku: "P35067", name: "Chrome", tint: "#878785", poster: 2, focus: [54, 49, 56, 49, 47, 49, 62, 52] },
].map(({ key, original, ...film }) => {
  const base = "/films/" + (key ?? film.name.toLowerCase());
  return {
    ...film,
    src: base + ".mp4",
    mobileSrc: original ? undefined : base + "-mobile.mp4",
    shotAt: original ? originalCut : tenSecondCut,
    tiles: [0, 1, 2].map((index) => base + "-" + index + ".webp"),
  };
});

export type Film = (typeof films)[number];

export function productFilm(sku: string | null | undefined, images: string[]) {
  return images[3] ? films.find((film) => film.sku === sku) : undefined;
}
