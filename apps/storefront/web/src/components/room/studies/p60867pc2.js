import * as T from "three";
import { finishChair as batch, glassTop } from "./dining.js";
import { cushion, fabric, padded, perimeter, welt } from "./living.js";

const { sin, cos, PI } = Math;

// Each channel is a shallow depression in one continuous fabric skin. Shape
// the stitching and its two raised shoulders in the same pattern coordinates.
function upholstery(k, parent, paint, size, channels, sculpt) {
  const [width, height, depth] = size;
  const radius = channels ? .043 : .036;
  const span = width - 2 * radius;
  function fill(p) {
    const u = 2 * p.x / span;
    const y = 2 * p.y / height, z = 2 * p.z / depth;
    const phase = (u + 1) * PI * channels;
    const fluted = channels && Math.abs(u) < .999;
    const wave = fluted ? Math.abs(sin(phase / 2)) ** .63 : 0;
    const seam = fluted ? (1 - wave) ** 3 : 0;
    // Pull the sampling grid towards each needle line so it stays narrow
    // even on the broad seat. Keep the outside edges on the frame.
    if (fluted) p.x -= .57 * sin(phase) * span / (2 * PI * channels);
    // A sewn flute is taut at the seam, then relaxes as it passes
    // over the waterfall. Small gathers radiate from the top corner.
    const roll = Math.max(0, y) ** 4 * Math.max(0, z) ** 4;
    const gather = (.5 + .5 * sin(43 * u + 8 * z - 6 * y)) ** 4 * roll;
    const loose = .0028 * sin(u * 21 + 4 * z) * cos(12 * z + 3 * y) - .005 * gather;
    const loft = .016 * wave - .005 * seam + loose;
    p.y += Math.max(0, y) * (loft + .011 * (1 - z * z));
    p.z += z * (.56 * loft + .007 * (1 - y * y));
    sculpt?.(p, y, z);
    return 1 - .46 * seam - .16 * gather - .28 * Math.max(0, -y) ** 4
      - .18 * Math.max(0, -z) ** 4 - .16 * (2 * p.x / width) ** 8;
  }
  const geo = padded(size, radius, [channels ? channels * 10 : 24, 8, depth > .4 ? 14 : 6], fill);
  const piece = k.mesh(parent, paint, geo);
  if (!channels) {
    const edge = perimeter(width, depth, radius, (x, z) => {
      const p = new T.Vector3(x, height / 2 - radius, z);
      fill(p);
      return p;
    });
    welt(k, piece, paint, edge, .0016, true);
    return;
  }
  for (let j = 1; j < channels; j++) {
    const x = span * (j / channels - .5);
    const top = height / 2 - radius, front = depth / 2 - radius;
    const path = [];
    function point(y, z) {
      const p = new T.Vector3(x, y, z);
      fill(p);
      path.push(p);
    }
    for (let i = 0; i <= 8; i++) point(top * (i / 4 - 1), depth / 2);
    for (let i = 1; i < 7; i++) {
      const a = i * PI / 14;
      point(top + radius * sin(a), front + radius * cos(a));
    }
    for (let i = 0; i <= 14; i++) point(height / 2, front * (1 - i / 7));
    welt(k, piece, paint, path, .00145);
  }
}

// P60867PC2 Avanzi. Scale estimated from the photos, chaise on the viewer's right.
export function main(k) {
  const sofa = k.group();
  const gunmetal = fabric(k, "#636266");
  const foot = k.mat("matte", "#211e20");
  // Keep the seat and chaise bounds independent so the camera still
  // accounts for the open corner after the seams have been batched.
  const pad = (size, centre, ...args) => {
    const part = k.group();
    upholstery(k, part, gunmetal, size, ...args);
    sofa.add(batch(k, part));
    part.position.set(...centre);
    return part;
  };
  pad([1.744, .35, .751], [-.4605, .205, -.241], 10);
  pad([1.491, .35, 1.127], [.971, .205, .129], 9).rotation.y = -PI / 2;

  // Low backs meet at the joint of the two modules and lean away at the crest.
  for (const [x, width] of [[-.571, 1.938], [.969, 1.142]]) {
    pad([width, .632, .265], [x, .346, -.7425], 0, (p, y, z) => {
      const load = Math.exp(-((p.y - .044) ** 2) / .006);
      p.z += Math.max(0, z) * (.025 - .066 * Math.max(0, y) - .009 * load);
    });
  }

  for (const side of [-1, 1]) {
    const fullHeight = side < 0;
    const h = fullHeight ? .632 : .298;
    const base = fullHeight ? .03 : .364;
    pad([.743, h, .226], [side * 1.421, base + h / 2, -.24], 5, (p, y, z) => {
      const rise = Math.max(0, (p.y + h / 2 + base - .36) / .302);
      p.z -= side * Math.max(0, side * z) * (.045 * rise - .012);
    }).rotation.y = -PI / 2;
    for (const x of [-1.46, -.565, .315, .475, 1.46]) {
      const end = x > .4 ? .8 : .061;
      k.cylinder(sofa, foot, .033, .031, .036, [x, .018, side < 0 ? -.795 : end], 20);
    }
  }

  cushion(k, sofa, fabric(k, "#534f52"), [.47, .47, .156], [-1.101, .593, -.461], [-.29, .33, .082]);
  cushion(k, sofa, fabric(k, "#d4d0cf"), [.433, .433, .147], [-.8, .58, -.326], [-.34, .23, -.067]);
  return sofa;
}

// P61425 Canberra, 120 × 60 × 45 cm. Separate open motifs on the ends and rails.
export function accent(k) {
  const table = k.group();
  const gold = k.mat("brass", "#e9c16a").clone();
  gold.metalness = .81;
  const clear = k.mat("glass", "#d9ebe7");
  const bar = (x, y, z, w, h, d) => k.box(table, gold, [w, h, d], [x, y, z], .0016);
  for (const side of [-1, 1]) {
    const x = side * .592;
    const z = side * .292;
    for (const y of [.103, .435]) {
      bar(0, y, z, 1.168, .016, .016);
      bar(x, y, 0, .016, .016, .568);
      const dir = y < .2 ? 1 : -1;
      bar(x, y + dir * .0515, 0, .014, .087, .014);
      bar(x, y + dir * .102, 0, .014, .014, .204);
      for (const sign of [-1, 1]) {
        bar(sign * .367, y + dir * .0525, z, .014, .089, .014);
        bar(sign * .472, y + dir * .104, z, .224, .014, .014);
      }
    }
    for (const sign of [-1, 1]) {
      bar(x, .223, sign * .292, .016, .44, .016);
      k.cylinder(table, gold, .007, .007, .004, [x, .002, sign * .292], 16);
      bar(x, .269, sign * .095, .014, .114, .014);
      bar(x, .269, sign * .193, .014, .014, .182);
    }
    bar(0, .105, side * .278, 1.168, .012, .012);
  }
  const edge = glassTop(k, table, clear, 1.2, .6, .45, .007, .003);
  edge.color.set("#345952");
  // Silvered glass shelf has a pale green cast even at a shallow viewing angle.
  const shelf = k.mat("mirror", "#bad4d3").clone();
  shelf.metalness = .54;
  // Expose the green cut of the silvered lower plate above its backing.
  const silver = k.mat("chrome", "#698782");
  k.box(table, silver, [1.167, .004, .567], [0, .113, 0], .0009);
  k.box(table, shelf, [1.165, .002, .565], [0, .116, 0], .0008);
  return batch(k, table);
}
