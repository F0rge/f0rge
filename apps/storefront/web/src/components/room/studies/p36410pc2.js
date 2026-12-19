import * as T from "three";
import { bedding, cloth, pad, sham } from "./bedroom.js";

const { PI } = Math;

function profile(points, depth, bevel, lip = bevel) {
  const shape = new T.Shape(points.map(([x, y]) => new T.Vector2(x, y)));
  return new T.ExtrudeGeometry(shape, {
    depth, bevelThickness: lip, bevelSize: bevel, bevelSegments: lip === bevel ? 2 : 1,
  });
}

// Olive herringbone with a pair of ivory selvedges. The runner is cut across
// the full width of the weave, even where it falls over the bed sides.
function runner(k, depth) {
  const wool = cloth(k, "fabric", "#fffaf2");
  const size = 256;
  const pixels = new Uint8Array(size * size * 4);
  for (let row = 0; row < size; row++) {
    const edge = Math.min(row, size - row - 1);
    const stripe = edge === 4 || (edge >= 9 && edge <= 12) || edge === 16;
    const yarn = stripe ? [180, 171, 148] : [51, 62, 46];
    for (let col = 0; col < size; col++) {
      const chevron = Math.abs(col % 16 - 8);
      const light = (row + chevron) % 4 < 2 ? .85 : 1.15;
      const i = 4 * (row * size + col);
      for (let c = 0; c < 3; c++) pixels[i + c] = light * yarn[c];
      pixels[i + 3] = 255;
    }
  }
  const map = new T.DataTexture(pixels, size, size);
  map.wrapS = T.RepeatWrapping;
  map.repeat.set(2, 1 / depth);
  map.generateMipmaps = true;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.needsUpdate = true;
  wool.map = map;
  return wool;
}

// P36410PC2 Eva. Scale estimated around a king extra-length mattress.
export function main(k) {
  const bed = k.group();
  // Retain the pale silver face when the mirror catches a dark wall.
  const chrome = k.mat("chrome", "#f5f9fa").clone();
  chrome.metalness = .77;
  chrome.roughness = .085;
  const velvet = cloth(k, "velvet", "#929194");
  const backing = k.mat("velvet", "#403938");
  const linen = k.mat("fabric", "#d9cfc2");
  const welt = k.mat("linen", "#b8aa9a");
  const graphite = k.mat("matte", "#302f31");
  k.box(bed, backing, [1.928, 1.483, .067], [0, .949, -1.0445], .005);
  k.box(bed, backing, [1.84, .347, .06], [0, .375, -.985], .006);

  // The seams pull the velvet back to a common dark backing at each edge.
  const tile = pad(.456, .272, .067);
  for (let row = 0; row < 4; row++) {
    for (let column = 0; column < 4; column++) {
      const panel = k.mesh(bed, velvet, tile, [(column - 1.5) * .46, .678 + row * .276, -1.012]);
      if ((column + row) % 2) panel.rotation.z = PI;
    }
  }

  // Three mirrored rails meet at mitres. The black foot flares inwards.
  const rail = profile([[.922, .205], [.968, .205], [.968, 1.69], [.922, 1.644]], .109, .001, .0025);
  const lintel = profile([[-.918, 1.646], [.918, 1.646], [.964, 1.692], [-.964, 1.692]], .109, .001, .0025);
  k.mesh(bed, chrome, lintel, [0, 0, -1.08]);
  const foot = profile([
    [-.015, .002], [.014, .002], [.011, .201], [-.058, .201],
    [-.04, .18], [-.031, .16], [-.026, .128],
  ], .032, .002);
  for (const s of [-1, 1]) {
    k.mesh(bed, chrome, rail, [0, 0, -1.08]).scale.x = s;
    k.box(bed, linen, [.914, .154, 2.04], [s * .46, .277, .06], .02);
    for (const z of [-.89, .963]) {
      k.mesh(bed, graphite, foot, [s * .793, 0, z]).scale.x = s;
    }
  }
  // The top welt turns the corner, then disappears against the head.
  const seam = [[.016, 1.075], [.054, 1.075], [.86, 1.075], [.89, 1.075],
    [.903, 1.072], [.909, 1.066], [.912, 1.055], [.912, 1.02], [.912, -.95]];
  const trim = k.pipe(bed, welt, seam.map(([x, z]) => [x, .349, z]), .0028);
  k.mesh(bed, welt, trim.geometry).scale.x = -1;
  const top = .538, from = .33, to = .932;
  bedding(k, bed, {
    top, bottom: .354, foot: 1.08, radius: .064, from, to,
    throwFabric: runner(k, to - from),
  });
  const cotton = cloth(k, "linen", "#fffcf6");
  const sage = cloth(k, "velvet", "#78836c");
  const cord = k.mat("linen", "#c5b7a3");
  const ivory = k.mat("linen", "#fff4dc");
  for (const s of [-1, 1]) {
    sham(k, bed, cotton, cord, [.86, .456, .115], [s * .437, top, -.83]);
    sham(k, bed, sage, ivory, [.484, .424, .105], [s * .402, top, -.62], { tuck: .048 });
  }
  sham(k, bed, cloth(k, "linen", "#dfcbb1"), k.mat("fabric", "#80644a"),
    [.686, .263, .088], [0, top, -.445], { tuck: .012, lean: .27 });
  return bed;
}

// P36441 Giotto. Black bevelled panels and a suspended brass ring.
export function accent(k) {
  const table = k.group();
  const brass = k.mat("brass", "#f6ca83").clone();
  brass.metalness = .69;
  brass.roughness = .21;
  const burnished = k.mat("brass", "#b7814b");
  const black = k.mat("ceramic", "#242428").clone();
  black.roughness = .105;
  black.metalness = .54;
  black.normalScale.multiplyScalar(.18);
  const recess = k.mat("matte", "#0f0e10");
  for (const s of [-1, 1]) {
    for (const z of [-.19, .19]) {
      k.box(table, brass, [.02, .434, .02], [s * .265, .222, z], .001);
      k.cylinder(table, recess, .009, .008, .005, [s * .265, .0025, z], 24);
    }
    for (const y of [.178, .429]) {
      k.box(table, brass, [.51, .02, .02], [0, y, s * .19], .001);
      k.box(table, brass, [.02, .02, .36], [s * .265, y, 0], .001);
    }
  }
  // Seat the glass in the lower rail with its bevel just above the brass.
  const shelf = profile([[-.25, -.175], [.25, -.175], [.25, .175], [-.25, .175]], .006, .005, .0018);
  k.mesh(table, black, shelf, [0, .183, 0]).rotation.x = -PI / 2;
  k.box(table, recess, [.534, .147, .39], [0, .5125, -.005], .002);
  const cap = profile([[-.268, -.193], [.268, -.193], [.268, .193], [-.268, .193]], .004, .007, .0018);
  k.mesh(table, black, cap, [0, .5842, 0]).rotation.x = -PI / 2;
  const end = profile([[-.177, -.051], [.177, -.051], [.177, .051], [-.177, .051]], .006, .021, .003);
  for (const s of [-1, 1]) {
    k.mesh(table, black, end, [s * .266, .512, 0]).rotation.y = s * PI / 2;
  }
  const drawer = profile([[-.248, -.048], [.248, -.048], [.248, .048], [-.248, .048]], .008, .021, .004);
  k.mesh(table, black, drawer, [0, .511, .188]);
  // Stepped escutcheon and turned collars around the hinge pin. Keep the
  // circular drop proud of the polished drawer so it can swing freely.
  k.box(table, burnished, [.026, .027, .003], [0, .512, .2015], .0012);
  k.box(table, brass, [.022, .023, .003], [0, .512, .204], .0014);
  k.box(table, brass, [.012, .014, .011], [0, .512, .21], .0015);
  const collar = [[.003, .005], [.005, .005], [.005, .006], [.0058, .0065],
    [.0058, .0085], [.0049, .009], [.0049, .01], [.004, .0105], [.0015, .0105]];
  const barrel = new T.LatheGeometry([
    ...collar.slice().reverse().map(([r, y]) => new T.Vector2(r, -y)),
    ...collar.map(([r, y]) => new T.Vector2(r, y)),
  ], 20);
  k.mesh(table, brass, barrel, [0, .512, .215]).rotation.z = PI / 2;
  k.rod(table, burnished, [-.0108, .512, .215], [.0108, .512, .215], .0016, 12);
  k.mesh(table, brass, new T.TorusGeometry(.022, .0035, 10, 48), [0, .49, .215]);
  return table;
}
