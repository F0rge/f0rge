import * as T from "three";

const { sin, cos, PI } = Math;

function profile(points, depth, bevel, lip = bevel) {
  const shape = new T.Shape(points.map(([x, y]) => new T.Vector2(x, y)));
  return new T.ExtrudeGeometry(shape, {
    depth, bevelThickness: lip, bevelSize: bevel, bevelSegments: lip === bevel ? 2 : 1,
  });
}

// Slightly gathered case with a pinched seam and a fuller upper face.
function pillowcase(k, parent, side) {
  const g = k.group(parent);
  g.position.set(side * .45, .632, -.676);
  g.rotation.y = side * -.02;
  const ivory = k.mat("linen", "#fffdf9");
  function outline(u, v) {
    return [.43 * u * (1 - .038 * v ** 2), 0, -.252 * v * (1 - .067 * u ** 2)];
  }
  for (const sign of [-1, 1]) {
    const cloth = new T.PlaneGeometry(2, 2, 56, 32);
    const p = cloth.attributes.position;
    for (let i = 0; i < p.count; i++) {
      const u = sin(p.getX(i) * PI / 2);
      const v = sin(p.getY(i) * PI / 2) * sign;
      const [x, , z] = outline(u, v);
      const fill = ((1 - u ** 4) * (1 - v ** 4)) ** .63;
      const fold = .009 * sin(39 * u + 2 * cos(13 * v) + side) + .006 * sin(24 * v + 5 * u);
      const height = sign > 0 ? .135 + fold * (1 - fill) : -.096;
      p.setXYZ(i, x, fill * height, z);
    }
    cloth.computeVertexNormals();
    k.mesh(g, ivory, cloth, [0, 0, 0]);
  }
  const seam = [];
  for (const s of [-1, 1]) {
    for (let i = 0; i < 12; i++) seam.push(outline(s * (1 - i / 6), s));
    for (let i = 0; i < 8; i++) seam.push(outline(-s, s * (1 - i / 4)));
  }
  k.pipe(g, k.mat("linen", "#f0eae1"), seam, .0018, true);
}

// P36410PC2 Eva. Scale estimated around a king extra-length mattress.
export function main(k) {
  const bed = k.group();
  // Retain the pale silver face when the mirror catches a dark wall.
  const chrome = k.mat("chrome", "#f5f9fa").clone();
  chrome.metalness = .46;
  const velvet = k.mat("velvet", "#929194").clone();
  velvet.vertexColors = true;
  const backing = k.mat("velvet", "#5a5451");
  const linen = k.mat("fabric", "#e7dfd4");
  const graphite = k.mat("matte", "#302f31");
  k.box(bed, backing, [1.928, 1.483, .067], [0, .949, -1.0445], .005);
  k.box(bed, backing, [1.84, .347, .06], [0, .375, -.985], .006);

  // The seams pull the velvet back to a common dark backing at each edge.
  const pad = new T.PlaneGeometry(2, 2, 22, 16);
  const p = pad.attributes.position;
  const nap = new T.BufferAttribute(new Float32Array(p.count * 3), 3);
  for (let i = 0; i < p.count; i++) {
    const x = sin(p.getX(i) * PI / 2);
    const y = sin(p.getY(i) * PI / 2);
    const crown = ((1 - x ** 6) * (1 - y ** 6)) ** .36;
    // Velvet catches the light unevenly, especially near compressed seams.
    const tone = (.8 + .2 * crown) * (1 + .072 * sin(i * 42.8 + cos(i * 7.3)));
    nap.setXYZ(i, tone, tone, tone);
    p.setXYZ(i, x * .23, y * .138, .051 * crown + .009 * (1 - x * x) * (1 - y * y));
  }
  pad.setAttribute("color", nap);
  pad.computeVertexNormals();
  for (let row = 0; row < 4; row++) {
    for (let column = 0; column < 4; column++) {
      const panel = k.mesh(bed, velvet, pad, [(column - 1.5) * .46, .678 + row * .276, -1.012]);
      if ((column + row) % 2) panel.rotation.z = PI;
    }
  }

  // Three mirrored rails meet at mitres. The black foot flares inwards.
  const rail = profile([[.922, .205], [.968, .205], [.968, 1.69], [.922, 1.644]], .109, .001);
  const lintel = profile([[-.918, 1.646], [.918, 1.646], [.964, 1.692], [-.964, 1.692]], .109, .001);
  k.mesh(bed, chrome, lintel, [0, 0, -1.08]);
  const foot = profile([
    [-.015, .002], [.014, .002], [.011, .201], [-.058, .201],
    [-.04, .18], [-.031, .16], [-.026, .128],
  ], .032, .002);
  for (const s of [-1, 1]) {
    k.mesh(bed, chrome, rail, [0, 0, -1.08]).scale.x = s;
    k.box(bed, linen, [.919, .154, 2.04], [s * .46, .277, .06], .011);
    for (const z of [-.89, .963]) {
      k.mesh(bed, graphite, foot, [s * .793, 0, z]).scale.x = s;
    }
    pillowcase(k, bed, s);
  }
  k.box(bed, linen, [1.838, .184, 2.04], [0, .446, .06], .027);
  const piping = [];
  for (const [a, b] of [[1, 1], [-1, 1], [-1, -1], [1, -1]]) {
    const start = Math.atan2(b, a) - PI / 4;
    for (let j = 0; j <= 4; j++) {
      const angle = start + j * PI / 8;
      piping.push([a * .892 + .023 * cos(angle), .526, .06 + b * .993 + .023 * sin(angle)]);
    }
    // Keep the long, straight runs tangent where they meet each corner.
    for (const t of [.97, 0, -.97]) {
      piping.push(a === b ? [a * .892 * t, .526, .06 + b * 1.016] : [a * .915, .526, .06 + b * .993 * t]);
    }
  }
  k.pipe(bed, k.mat("fabric", "#cfc5b7"), piping, .0022, true);
  return bed;
}

// P36441 Giotto. Black bevelled panels and a suspended brass ring.
export function accent(k) {
  const table = k.group();
  const brass = k.mat("brass", "#f6ca83").clone();
  brass.metalness = .53;
  const black = k.mat("ceramic", "#242428");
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
  k.box(table, black, [.511, .01, .361], [0, .182, 0], .001);
  k.box(table, recess, [.534, .147, .39], [0, .5125, -.005], .002);
  k.box(table, black, [.55, .004, .4], [0, .588, 0], .001);
  const end = profile([[-.177, -.051], [.177, -.051], [.177, .051], [-.177, .051]], .006, .021, .003);
  for (const s of [-1, 1]) {
    k.mesh(table, black, end, [s * .266, .512, 0]).rotation.y = s * PI / 2;
  }
  const drawer = profile([[-.248, -.048], [.248, -.048], [.248, .048], [-.248, .048]], .008, .021, .004);
  k.mesh(table, black, drawer, [0, .511, .188]);
  k.box(table, brass, [.017, .018, .003], [0, .512, .201], .0007);
  k.box(table, brass, [.013, .016, .019], [0, .512, .2085], .001);
  k.mesh(table, brass, new T.TorusGeometry(.02, .0032, 12, 48), [0, .491, .214]);
  return table;
}
