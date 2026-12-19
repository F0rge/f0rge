import * as T from "three";
import { finishChair, glassTop, shaded, topstitch } from "./dining.js";

// Sweep counter-clockwise sections. Separate cap vertices preserve crisp hems
// while shared vertices over each curved surface keep reflections continuous.
function sweep(sections, project) {
  const vertices = [], uv = [], faces = [];
  const count = sections[0].length;
  const length = sections.length;
  sections.forEach((section, row) => {
    section.forEach((point, i) => {
      vertices.push(...point);
      uv.push(i / count, row / (length - 1));
      if (!row) return;
      const a = (row - 1) * count + i;
      const b = (row - 1) * count + (i + 1) % count;
      faces.push(a, b, a + count, b, b + count, a + count);
    });
  });
  for (const section of [sections[0], sections[length - 1]]) {
    const start = vertices.length / 3;
    const profile = section.map(project);
    section.forEach((p, i) => {
      vertices.push(...p);
      uv.push(profile[i].x, profile[i].y);
    });
    for (const tri of T.ShapeUtils.triangulateShape(profile, [])) {
      if (section === sections[0]) tri.reverse();
      faces.push(...tri.map(i => start + i));
    }
  }
  const geo = new T.BufferGeometry();
  geo.setAttribute("position", new T.Float32BufferAttribute(vertices, 3));
  geo.setAttribute("uv", new T.Float32BufferAttribute(uv, 2));
  geo.setIndex(faces);
  geo.computeVertexNormals();
  return geo;
}

const plan = ([x, , z]) => new T.Vector2(x, -z);

// P61601 Chela Round. Three concave faces meet at chamfered vertical stiles.
export function main(k) {
  const g = k.group();
  const gold = k.mat("brass", "#f3ca78");
  const trim = k.mat("chrome", "#e7b762");
  const turn = 2 * Math.PI / 3;
  // Match the vertical brushing of the curved sheets. Keep the kit's
  // shared cylinder unchanged for the other hardware in the room.
  const stile = new T.CylinderGeometry(.042, .042, .721, 40);
  const uv = stile.attributes.uv;
  for (let i = 0; i < uv.count; i++) uv.setXY(i, uv.getY(i) * .721, uv.getX(i) * .264);
  const contour = [];
  for (let i = 0; i < 3; i++) {
    const corner = (index, x, z) => new T.Vector2(x, z).rotateAround(new T.Vector2(), -turn * index);
    const arc = new T.CubicBezierCurve(
      corner(i, .039, .348), corner(i, .04, .102),
      corner(i + 1, -.04, .102), corner(i + 1, -.039, .348)
    );
    contour.push(...arc.getPoints(48));
    const { x, y: z } = corner(i, 0, .354);
    // Narrow rolled returns and a recessed foot on each of the three corners.
    k.cylinder(g, k.mat("metal", "#554535"), .036, .035, .006, [x, .003, z], 32);
    k.mesh(g, gold, stile, [x, .3745, z]);
    k.cylinder(g, trim, .0425, .041, .009, [x, .0105, z], 32);
    k.cylinder(g, trim, .041, .0425, .008, [x, .738, z], 32);
    k.cylinder(g, gold, .034, .035, .002, [x, .743, z], 32);
  }
  const shell = [[.006, .975], [.007, .996], [.01, 1], [.734, 1],
    [.737, .996], [.738, .982], [.742, .982]];
  const pedestal = sweep(shell.map(([y, scale]) =>
    contour.map(p => [p.x * scale, y, p.y * scale])), plan);
  // Brush the metal vertically. Use real height through the rolled returns
  // so the narrow end bands and the long faces have the same finish.
  const grain = pedestal.attributes.uv;
  for (let i = 0; i < shell.length * contour.length; i++) {
    grain.setXY(i, pedestal.attributes.position.getY(i), grain.getX(i) * 2.16);
  }
  shaded(k, g, gold, pedestal, p => .72 + .28 * T.MathUtils.smoothstep(p.y, .01, .16));
  // A turned bead follows the scalloped outline just below the glass.
  k.pipe(g, trim, contour.map(p => [p.x, .734, p.y]), .0024, true);
  finishChair(k, g);
  glassTop(k, g, k.mat("glass", "#e0f0ef"), 1.5, 1.5, .76, .016, .75);
  return g;
}

// P62666 Alba. The crown and rolled arm profiles are estimated from the photos.
export function accent(k) {
  const g = k.group();
  const steel = k.mat("chrome", "#e4e0da");
  const tweed = k.mat("fabric", "#585552");
  const welt = k.mat("fabric", "#393633");
  const thread = k.mat("fabric", "#827b73");
  const glide = k.mat("matte", "#22201f");
  for (const side of [-1, 1]) {
    for (const [offset, z] of [[.254, .207], [.105, -.17]]) {
      const x = side * offset;
      k.box(g, steel, [.02, .668, .02], [x, .338, z], .0018);
      k.box(g, glide, [.019, .005, .019], [x, .0025, z], .001);
      k.box(g, steel, [.022, .019, .022], [x, .014, z], .001);
      k.box(g, steel, [.023, .009, .023], [x, .659, z], .001);
      // Seat brackets tuck into the pan and sleeve the chrome uprights.
      k.box(g, steel, [.045, .014, .022], [x - side * .012, .356, z + (z < 0 ? .004 : 0)], .0016);
    }
  }

  // The straight seat front transitions into a semicircular rear.
  const seat = new T.Shape();
  seat.moveTo(-.21, -.24);
  seat.lineTo(.21, -.24);
  seat.quadraticCurveTo(.245, -.24, .245, -.205);
  seat.lineTo(.245, -.02);
  seat.bezierCurveTo(.245, .12, .147, .185, 0, .185);
  seat.bezierCurveTo(-.147, .185, -.245, .12, -.245, -.02);
  seat.lineTo(-.245, -.205);
  seat.quadraticCurveTo(-.245, -.24, -.21, -.24);
  const outline = seat.getSpacedPoints(72).slice(0, -1);
  const ring = (y, s) => outline.map(p => [s * p.x, y, -s * p.y]);
  function pad(levels) {
    const geo = sweep(levels.map(([y, s]) => ring(y, s)), plan);
    const { position, uv } = geo.attributes;
    for (let i = 0; i < position.count; i++) {
      uv.setXY(i, position.getX(i), position.getZ(i));
    }
    return geo;
  }
  k.mesh(g, steel, pad([[.349, .988], [.351, .997], [.364, .997], [.366, .988]]));
  const cushion = pad([[.365, .969], [.369, .994], [.38, 1], [.399, .978],
    [.425, .91], [.448, .79], [.464, .61], [.476, .35], [.48, .1]]);
  shaded(k, g, tweed, cushion, p => .995 - .3 * (1 - T.MathUtils.smoothstep(p.y, .365, .431)));
  k.pipe(g, welt, ring(.38, 1), .00165, true);
  topstitch(k, g, thread, ring(.388, .991), .00067, true);

  // The arm return curls outward over the square posts. Sweep it from
  // the left arm around the back to the right, with inset stitched ends.
  const profile = new T.CatmullRomCurve3([
    [.207, .596], [.217, .573], [.238, .574], [.248, .593],
    [.25, .653], [.258, .663], [.285, .666], [.299, .682],
    [.294, .705], [.273, .718], [.241, .717], [.215, .697], [.206, .655]
  ].map(([x, y]) => new T.Vector3(x, y, 0)), true).getSpacedPoints(36).slice(0, -1);
  const section = (angle, z = .06, s = 1) => profile.map(p => {
    const r = .25 + (p.x - .25) * s;
    return [r * Math.sin(angle), .65 + (p.y - .65) * s, z - r * Math.cos(angle)];
  });
  const half = Math.PI / 2;
  const rings = Array.from({ length: 49 }, (_, i) => section((i - 24) * half / 24));
  for (const [z, scale] of [[.17, 1], [.222, 1], [.231, .974], [.235, .91]]) {
    rings.unshift(section(-half, z, scale));
    rings.push(section(half, z, scale));
  }
  // Dress the rolled arm with a cord at the outside shoulder. Follow the
  // same section vertices through both returns to keep it seated at the ends.
  const shoulder = profile.indexOf(profile.reduce((a, b) => a.x > b.x ? a : b));
  k.pipe(g, welt, rings.map(row => row[shoulder]), .0021);
  topstitch(k, g, thread, rings.map(row => row[shoulder + 1]), .00064);
  const roll = sweep(rings, ([x, y]) => new T.Vector2(Math.abs(x), y));
  const { uv } = roll.attributes;
  for (let i = 0; i < rings.length * profile.length; i++) uv.setXY(i, uv.getX(i) * .39, uv.getY(i) * 1.14);
  shaded(k, g, tweed, roll, p => .98 - .23 * (1 - T.MathUtils.smoothstep(p.y, .573, .646))
    - .24 * Math.exp(-(((p.y - .658) / .012) ** 2)));
  for (const side of [-1, 1]) {
    k.pipe(g, welt, section(side * half, .231, .974), .0015, true);
    k.pipe(g, welt, section(side * Math.PI / 6), .0011, true);
    topstitch(k, g, thread, section(side * (Math.PI / 6 + .021)), .00064, true);
  }
  return finishChair(k, g);
}
