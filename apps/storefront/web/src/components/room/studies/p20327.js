import { finishChair as batch } from "./dining.js";
import { serenaTop } from "./living.js";
import { kidman } from "./p20328.js";

// P20327 Kidman Loveseat, Pebble Grey. The 188 cm frame has three channels.
export function main(k) {
  return kidman(k, 1.88, "#929094");
}

function apron(k, table, chrome) {
  const liner = k.mat("matte", "#393733");
  // A fine recessed line separates the slab and the open perimeter frame.
  for (const sign of [-1, 1]) {
    const z = sign * 0.172;
    const x = 0.009 + sign * 0.331;
    k.box(table, chrome, [0.682, 0.025, 0.02], [0.009, 0.5065, z], 0.0014);
    k.box(table, chrome, [0.02, 0.025, 0.324], [x, 0.5065, 0], 0.0014);
    k.box(table, liner, [0.676, 0.002, 0.014], [0.009, 0.52, z], 0.0004);
    k.box(table, liner, [0.014, 0.002, 0.33], [x, 0.52, 0], 0.0004);
  }
}

// P62676PC2 Serena Chrome Side Table, 70 × 40 × 55 cm. The flat stock
// forms a T at floor level, with the right-hand crossbar inset from the end.
export function accent(k) {
  const table = k.group();
  const chrome = k.mat("chrome", "#f6f5f3");
  const glide = k.mat("matte", "#282523");
  const left = -0.341;
  const right = 0.204;
  const strap = 0.056;
  const gauge = 0.018;
  const edge = 0.0015;

  // All three uprights extend 5 mm above the slab.
  const posts = [
    [left, 0, gauge, strap],
    [right, -0.191, strap, gauge],
    [right, 0.191, strap, gauge],
  ];
  for (const [x, z, width, depth] of posts) {
    k.box(table, chrome, [width, 0.542, depth], [x, 0.274, z], edge);
    k.box(table, chrome, [width, 0.005, depth], [x, 0.5475, z], .001);
    k.box(table, glide, [width - 0.006, 0.003, depth - 0.006], [x, 0.0015, z], 0.001);
  }

  // The runner is raised off the floor by the three post glides. A fourth
  // pad carries the inside elbow where the two strips meet.
  k.box(table, glide, [strap - 0.008, 0.003, strap - 0.008], [right, 0.0015, 0], 0.001);
  const start = left + gauge / 2;
  const end = right - strap / 2;
  k.box(table, chrome, [end - start, gauge, strap], [(start + end) / 2, 0.012, 0], edge);
  k.box(table, chrome, [strap, gauge, 0.364], [right, 0.012, 0], edge);

  apron(k, table, chrome);
  serenaTop(k, table, "#fbfaf6", [0.681, 0.024, 0.363], [0.009, 0.533, 0], 0.0038);
  return batch(k, table);
}
