import * as T from "three";

const { sin, cos, PI } = Math;

// Each channel is a shallow depression in one continuous fabric skin. Sample
// more densely at the stitches so the grooves carry over the rounded front.
function upholstery(k, parent, paint, size, centre, channels, sculpt) {
  const geo = new T.BoxGeometry(2, 2, 2, channels ? channels * 10 : 30, 18, 24);
  const position = geo.attributes.position;
  const shade = new T.BufferAttribute(new Float32Array(3 * position.count), 3);
  const half = new T.Vector3(...size).multiplyScalar(.5);
  const radius = channels ? .043 : .036;
  const core = half.clone().subScalar(radius);
  const low = core.clone().negate();
  const p = new T.Vector3();
  const near = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(position, i);
    const phase = (p.x + 1) * PI * channels;
    p.x = channels ? p.x - .66 * sin(phase) / (PI * channels) : sin(p.x * PI / 2);
    p.y = sin(p.y * PI / 2);
    p.z = sin(p.z * PI / 2);
    const wave = channels ? Math.abs(sin((p.x + 1) * PI * channels / 2)) ** .48 : 1;
    // A trace of occlusion at each stitch keeps the seam visible in flat light.
    const value = 1 - .24 * (1 - wave) ** 4;
    shade.setXYZ(i, value, value, value);
    p.multiply(half);
    near.copy(p).clamp(low, core);
    p.sub(near).setLength(radius).add(near);
    const y = p.y / half.y;
    const z = p.z / half.z;
    const loft = .015 * wave - .008;
    if (y > 0) p.y += y * (loft + .012 * (1 - z * z));
    p.z += z * (.52 * loft + .007 * (1 - y * y));
    sculpt?.(p, y, z);
    position.setXYZ(i, p.x, p.y, p.z);
  }
  geo.setAttribute("color", shade);
  geo.computeVertexNormals();
  return k.mesh(parent, paint, geo, centre);
}

// A stitched knife edge, plump middle and small tension folds near each corner.
function cushion(k, sofa, color, width, centre, yaw, roll) {
  const geo = new T.BoxGeometry(2, 2, 2, 36, 36, 2);
  const pos = geo.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const x = sin(pos.getX(i) * PI / 2);
    const y = sin(pos.getY(i) * PI / 2);
    const fullness = ((1 - x * x) * (1 - y * y)) ** .48;
    const crease = .006 * (x ** 8 * sin(23 * y + x) + y ** 8 * cos(29 * x - y));
    pos.setXYZ(i, width * x * (.455 + .045 * y * y), width * y * (.448 + .052 * x * x),
      pos.getZ(i) * (.003 + fullness * .103) + crease);
  }
  geo.computeVertexNormals();
  k.mesh(sofa, k.mat("fabric", color), geo, centre).rotation.set(-.27, yaw, roll, "YXZ");
}

// P60867PC2 Avanzi. Scale estimated from the photos, chaise on the viewer's right.
export function main(k) {
  const sofa = k.group();
  const gunmetal = k.mat("fabric", "#636266").clone();
  gunmetal.vertexColors = true;
  const thread = k.mat("fabric", "#504c50");
  const foot = k.mat("matte", "#211e20");
  const pad = (...args) => upholstery(k, sofa, gunmetal, ...args);
  pad([1.711, .35, .751], [-.46, .205, -.241], 10);
  pad([1.491, .35, 1.127], [.971, .205, .129], 9).rotation.y = -PI / 2;

  // Low backs meet at the joint of the two modules and lean away at the crest.
  for (const [x, width] of [[-.574, 1.932], [.97, 1.14]]) {
    pad([width, .632, .265], [x, .346, -.7425], 0, (p, y, z) => {
      p.z += Math.max(0, z) * (.025 - .066 * Math.max(0, y));
    });
    k.rod(sofa, thread, [x - width / 2 + .035, .675, -.665],
      [x + width / 2 - .035, .675, -.665], .0016);
  }

  for (const side of [-1, 1]) {
    const fullHeight = side < 0;
    const h = fullHeight ? .632 : .298;
    const base = fullHeight ? .03 : .364;
    pad([.743, h, .226], [side * 1.427, base + h / 2, -.24], 5, (p, y, z) => {
      const rise = Math.max(0, (p.y + h / 2 + base - .36) / .302);
      p.z -= side * Math.max(0, side * z) * (.045 * rise - .012);
    }).rotation.y = -PI / 2;
    for (const x of [-1.46, -.565, .315, .475, 1.46]) {
      const end = x > .4 ? .8 : .061;
      k.cylinder(sofa, foot, .033, .031, .036, [x, .018, side < 0 ? -.795 : end], 20);
    }
  }

  cushion(k, sofa, "#534f52", .47, [-1.08, .594, -.419], .33, .082);
  cushion(k, sofa, "#d4d0cf", .433, [-.78, .581, -.295], .13, .045);
  return sofa;
}

// P61425 Canberra, 120 × 60 × 45 cm. Separate open motifs on the ends and rails.
export function accent(k) {
  const table = k.group();
  const gold = k.mat("brass", "#e9c16a").clone();
  gold.metalness = .81;
  const clear = k.mat("glass", "#d9ebe7");
  const edge = k.mat("metal", "#345952");
  const bar = (x, y, z, w, h, d) => k.box(table, gold, [w, h, d], [x, y, z], .0016);
  for (const side of [-1, 1]) {
    const x = side * .592;
    const z = side * .292;
    for (const y of [.103, .435]) {
      bar(0, y, z, 1.168, .016, .016);
      bar(x, y, 0, .016, .016, .568);
      const dir = y < .2 ? 1 : -1;
      bar(x, y + dir * .052, 0, .014, .09, .014);
      bar(x, y + dir * .102, 0, .014, .014, .204);
      for (const sign of [-1, 1]) {
        bar(sign * .367, y + dir * .052, z, .014, .092, .014);
        bar(sign * .472, y + dir * .104, z, .224, .014, .014);
      }
    }
    for (const sign of [-1, 1]) {
      bar(x, .223, sign * .292, .016, .44, .016);
      k.cylinder(table, gold, .007, .007, .004, [x, .002, sign * .292], 16);
      bar(x, .269, sign * .095, .014, .114, .014);
      bar(x, .269, sign * .193, .014, .014, .182);
    }
    bar(0, .105, side * .279, 1.164, .012, .012);
    k.box(table, edge, [1.194, .004, .001], [0, .4465, side * .2995]);
    k.box(table, edge, [.001, .004, .595], [side * .5995, .4465, 0]);
  }
  k.box(table, clear, [1.199, .007, .599], [0, .4465, 0], .001);
  // Silvered glass shelf has a pale green cast even at a shallow viewing angle.
  const shelf = k.mat("mirror", "#bad4d3").clone();
  shelf.metalness = .54;
  k.box(table, shelf, [1.167, .006, .567], [0, .114, 0], .001);
  return table;
}
