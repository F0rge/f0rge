import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { finishChair, glassTop, shaded, topstitch } from "./dining.js";

// Saturn P61399, 180 × 100 × 76 cm. The four mirrored blades flare in both axes.
export function main(k) {
  const g = k.group();
  const steel = k.mat("chrome", "#f0efed");
  const satin = k.mat("metal", "#e2e4e3");
  k.box(g, k.mat("matte", "#373737"), [0.785, 0.005, 0.532], [0, 0.0025, 0], 0.002);
  k.box(g, steel, [.81, .026, .56], [0, .023, 0], .003);
  k.box(g, satin, [.802, .006, .552], [0, .007, 0], .0015);
  glassTop(k, g, k.mat("glass", "#e3efed"), 1.8, 1, .76, .012, .012);

  // Shear the section to leave horizontal mitres against the foot and top plates.
  const blade = new RoundedBoxGeometry(0.113, 0.691, 0.054, 3, 0.0018);
  blade.rotateY(0.75);
  blade.applyMatrix4(new T.Matrix4().makeShear(0, 0, 0.254 / 0.691, 0.189 / 0.691, 0, 0));
  const arm = k.group();
  k.mesh(arm, steel, blade, [.229, .3815, .1835]);
  // Step the socket down to the stem and inset the fixing in its top disk.
  k.box(arm, satin, [.127, .005, .068], [.102, .0385, .089], .0015).rotation.y = .75;
  k.box(arm, steel, [.12, .005, .063], [.104, .043, .091], .001).rotation.y = .75;
  k.box(arm, satin, [.118, .005, .062], [.356, .7295, .278], .001).rotation.y = .75;
  k.cylinder(arm, steel, .024, .031, .006, [.356, .735, .278], 32);
  k.cylinder(arm, steel, .035, .034, .008, [.356, .742, .278], 32);
  k.cylinder(arm, satin, .031, .031, .002, [.356, .747, .278], 32);
  k.cylinder(arm, steel, .007, .008, .001, [.356, .7476, .278], 24);
  finishChair(k, arm);
  for (const x of [-1, 1]) {
    for (const z of [-1, 1]) {
      const copy = arm.clone();
      copy.scale.set(x, 1, z);
      g.add(copy);
    }
  }
  return g;
}

// Lofts rounded rectangular rings with continuous fabric coordinates across the faces.
function panel(profile, power, point) {
  const vertices = [], uv = [], indices = [];
  const count = 80;
  let previous = 0;
  for (const [radius, depth] of profile) {
    const start = vertices.length / 3;
    const size = radius === 0 ? 1 : count;
    for (let i = 0; i < size; i++) {
      const [x, y] = ring(i / count, radius, power);
      vertices.push(...point(x, y, depth));
      // Cut the fabric flat before wrapping it around the shoulders.
      if (point === wrap) uv.push(x * .52, y * .23);
      else {
        // Continue the flat pattern down the vertical band at the seat lip.
        const roll = radius ? Math.max(0, .452 - depth) / radius : 0;
        uv.push(x * (.235 + roll), y * (.25 + roll));
      }
    }
    // A single centre vertex closes each end of the loft.
    for (let i = 0; start && i < count; i++) {
      const next = (i + 1) % count;
      if (start - previous === 1) indices.push(previous, start + i, start + next);
      else if (size === 1) indices.push(previous + i, start, previous + next);
      else indices.push(previous + i, start + i, start + next, previous + i, start + next, previous + next);
    }
    previous = start;
  }
  const geo = new T.BufferGeometry();
  geo.setAttribute("position", new T.Float32BufferAttribute(vertices, 3));
  geo.setAttribute("uv", new T.Float32BufferAttribute(uv, 2));
  geo.setIndex(indices);
  geo.computeVertexNormals();
  return geo;
}

function ring(t, radius, power) {
  const x = Math.cos(2 * Math.PI * t), y = Math.sin(2 * Math.PI * t);
  const r = radius / (Math.abs(x) ** power + Math.abs(y) ** power) ** (1 / power);
  return [r * x, r * y];
}

// Bend the whole back into a tub, widening at the shoulders and dipping at the arms.
function wrap(u, v, offset) {
  const h = (v + 1) / 2;
  const angle = u * (1.66 + 0.59 * h);
  const radius = 0.226 + 0.067 * h + offset;
  const rise = 0.283 + 0.155 * Math.exp(-4.7 * u * u);
  return [radius * Math.sin(angle), 0.382 + h * rise, -radius * Math.cos(angle) + 0.024 - 0.029 * h];
}

// Zoe P62663, 82 cm tall. Seat width and depth estimated from the catalogue views.
export function accent(k) {
  const g = k.group();
  const weave = k.mat("fabric", "#a5a4a2");
  const hide = k.mat("leather", "#aba59c");
  const welt = k.mat("leather", "#7c756e");
  const graphite = k.mat("metal", "#63615f");
  const rubber = k.mat("matte", "#282623");

  // The rear half of each cushion ring follows the tub, tapering inside the
  // leather shell. Keep a wider, softly squared lip at the front of the seat.
  const seat = (u, v, y) => {
    if (v <= 0) return [u * (0.235 - 0.026 * v), y, 0.024 - 0.257 * v];
    const radius = (Math.abs(u) ** 3.2 + v ** 3.2) ** (1 / 3.2);
    const scale = 0.235 * radius / Math.hypot(u, v);
    return [u * scale, y, 0.024 - v * scale];
  };
  const cushion = [
    [0, 0.474], [0.4, 0.477], [0.7, 0.474], [0.86, 0.469], [0.928, 0.46],
    [0.966, 0.451], [0.99, 0.44], [1, 0.425], [0.994, 0.412], [0.98, 0.405],
    [0.957, 0.401], [0.967, 0.397], [0.97, 0.387], [0.96, 0.377], [0.927, 0.372], [0, 0.372],
  ];
  shaded(k, g, weave, panel(cushion, 3.2, seat), p =>
    1 - .25 * T.MathUtils.smoothstep(-p.z, .065, .21)
      - .22 * Math.exp(-(((p.y - .401) / .006) ** 2))
      - .18 * (1 - T.MathUtils.smoothstep(p.y, .37, .426)));
  const seam = (r, p, project, depth) =>
    Array.from({ length: 40 }, (_, i) => project(...ring(i / 40, r, p), depth));
  const binding = k.mat("fabric", "#918e8a");
  k.pipe(g, binding, seam(.966, 3.2, seat, .451), .0013, true);
  topstitch(k, g, binding, seam(.979, 3.2, seat, .445), .0005, true);

  const lining = Array.from({ length: 15 }, (_, i) => [i * 0.06, -0.035 + i * i * 0.000037]);
  lining.push([0.92, -0.024], [0.97, -0.017], [0.993, -0.009], [1, 0],
    [0.992, 0.009], [0.974, 0.016], [0.93, 0.022], [0.88, 0.023]);
  shaded(k, g, weave, panel(lining, 5, wrap), p =>
    .99 - .26 * (1 - T.MathUtils.smoothstep(p.y, .43, .56)));
  const outside = Array.from({ length: 17 }, (_, i) => [.88 - i * .055, .023]);
  // The leather eases into a narrow seam over each shoulder.
  const leather = panel(outside, 5, wrap);
  const { position, uv } = leather.attributes;
  const dart = u => Math.exp(-(((Math.abs(u) - .58) / .026) ** 2));
  function cover(u, v, allowance = 0) {
    const r = (Math.abs(u) ** 5 + Math.abs(v) ** 5) ** .2;
    const loft = .01 * (1 - (r / .88) ** 2);
    return wrap(u, v, .023 + loft * (1 - .7 * dart(u)) + allowance);
  }
  for (let i = 0; i < position.count; i++) {
    position.setXYZ(i, ...cover(uv.getX(i) / .52, uv.getY(i) / .23));
  }
  leather.computeVertexNormals();
  shaded(k, g, hide, leather, (p, i) =>
    1 - .23 * dart(uv.getX(i) / .52) - .25 * (1 - T.MathUtils.smoothstep(p.y, .38, .55)));
  k.pipe(g, welt, seam(.88, 5, wrap, .023), .0023, true);
  topstitch(k, g, welt, seam(.856, 5, wrap, .0233), .00048, true);

  // The charcoal legs flare into shallow collars beneath the seat.
  const leg = new T.LatheGeometry([
    [0.008, 0], [0.011, 0.8], [0.012, 0.91], [0.014, 0.965], [0.018, 1],
  ].map(([r, y]) => new T.Vector2(r, y)), 20);
  leg.normalizeNormals();
  for (const side of [-1, 1]) {
    const stitch = u => Array.from({ length: 13 }, (_, i) => cover(side * u, (i - 6) * .142, .001));
    k.pipe(g, welt, stitch(.58), .0017);
    topstitch(k, g, welt, stitch(.593), .00065);
    for (const front of [-1, 1]) {
      const foot = new T.Vector3(side * (front > 0 ? 0.207 : 0.247), 0.005, front * 0.224);
      k.cylinder(g, graphite, .023, .017, .007, [side * .165, .369, front * .143 + .025], 20);
      const axis = new T.Vector3(side * 0.163, 0.386, front * 0.141 + 0.025).sub(foot);
      const post = k.mesh(g, graphite, leg, foot.toArray());
      post.scale.y = axis.length();
      post.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), axis.normalize());
      k.cylinder(g, rubber, 0.008, 0.007, 0.008, [foot.x, 0.004, foot.z], 20);
    }
  }
  return finishChair(k, g);
}
