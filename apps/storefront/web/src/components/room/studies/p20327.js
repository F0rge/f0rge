import { kidman } from "./p20328.js";

// P20327 Kidman Loveseat, Pebble Grey. The 188 cm frame has three channels.
export function main(k) {
  return kidman(k, 1.88, "#929094");
}

// Keep the grey veins running over the polished edge of the stone. Each of the
// four narrow faces unfolds outwards from the top instead of repeating the map.
function marbleTop(k, table) {
  const marble = k.mat("marble", "#fbfaf6");
  const slab = k.box(table, marble, [0.681, 0.024, 0.363], [0.009, 0.533, 0], 0.0038);
  // The kit caches box geometry, so customise only this slab's UVs.
  slab.geometry = slab.geometry.clone();
  const { position, normal, uv } = slab.geometry.attributes;
  for (let i = 0; i < position.count; i++) {
    const drop = 0.012 - position.getY(i);
    const x = position.getX(i) + drop * normal.getX(i);
    const z = position.getZ(i) + drop * normal.getZ(i);
    uv.setXY(i, 0.28 + z + 0.12 * x, 0.5 - 1.05 * x);
  }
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
    k.box(table, chrome, [width, 0.547, depth], [x, 0.2765, z], edge);
    k.box(table, glide, [width - 0.006, 0.003, depth - 0.006], [x, 0.0015, z], 0.001);
  }

  const start = left + gauge / 2;
  const end = right - strap / 2;
  k.box(table, chrome, [end - start, gauge, strap], [(start + end) / 2, 0.012, 0], edge);
  k.box(table, chrome, [strap, gauge, 0.364], [right, 0.012, 0], edge);

  apron(k, table, chrome);
  marbleTop(k, table);
  return table;
}
