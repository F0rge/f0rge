import * as T from "three";
import { smoothNormals } from "./kit.js";

const { sin, cos, abs, PI } = Math;

// Keep contact shading local to the upholstery. The kit's cached material
// can also be used on objects without a vertex colour attribute.
export function fabric(k, colour) {
  const mat = k.mat("fabric", colour).clone();
  mat.vertexColors = true;
  return mat;
}

// Keep the cutting pattern's separate UV islands, but smooth their shared
// edges after sculpting. Otherwise specular ridges show up across every roll.
export function finish(geometry, sculpt) {
  const { position, normal, uv } = geometry.attributes;
  const shade = new T.BufferAttribute(new Float32Array(3 * position.count), 3);
  const p = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(position, i);
    const tone = sculpt(p, i, uv, normal);
    position.setXYZ(i, p.x, p.y, p.z);
    shade.setXYZ(i, tone, tone, tone);
  }
  geometry.setAttribute("color", shade);
  return smoothNormals(geometry);
}

// Sample the flat faces evenly, with three extra rows at each rolled edge.
// The same pattern coordinates also drive the piping and drawn-in seams.
export function padded(size, radius, grid, sculpt) {
  const core = new T.Vector3(...size).multiplyScalar(0.5).subScalar(radius);
  const lower = core.clone().negate();
  const inner = new T.Vector3();
  const counts = grid.map(n => n + 6);
  const mesh = new T.BoxGeometry(2, 2, 2, ...counts);
  return finish(mesh, (p, i, uv, normal) => {
    for (let axis = 0; axis < 3; axis++) {
      const row = Math.round(p.getComponent(axis) * counts[axis]);
      const flat = T.MathUtils.clamp(row, -grid[axis], grid[axis]);
      p.setComponent(axis, flat / grid[axis] * core.getComponent(axis) + (row - flat) * radius / 6);
    }
    inner.copy(p).clamp(lower, core);
    p.sub(inner).setLength(radius).add(inner);
    // Include the arc length on the rolls, where a planar projection
    // would pinch the yarn and stretch the last row of the weave.
    const u = normal.getX(i) ? "z" : "x", v = normal.getY(i) ? "z" : "y";
    const face = normal.getX(i) ? "x" : normal.getY(i) ? "y" : "z";
    const depth = abs(p[face] - inner[face]);
    uv.setXY(i, inner[u] + radius * Math.atan2(p[u] - inner[u], depth),
      inner[v] + radius * Math.atan2(p[v] - inner[v], depth));
    return sculpt(p);
  });
}

// Lay a narrow cord into the cover. Use its physical length and
// circumference to keep the weave aligned along the seam.
export function welt(k, parent, cloth, points, radius = 0.0017, closed = false) {
  // A cord is enclosed in folded fabric. Allow for both layers of cloth.
  const roll = radius * 1.6;
  const path = new T.CatmullRomCurve3(points, closed);
  const length = path.getLength();
  const steps = Math.max(points.length, Math.ceil(length / 0.018));
  const cord = new T.TubeGeometry(path, steps, roll, 6, closed);
  const { uv } = cord.attributes;
  const colour = new Float32Array(3 * uv.count).fill(0.56);
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, uv.getX(i) * length, uv.getY(i) * 2 * PI * roll);
  }
  cord.setAttribute("color", new T.BufferAttribute(colour, 3));
  k.mesh(parent, cloth, cord).castShadow = false;
}

// A rounded seam path in the flat pattern, sampled through the same
// deformation as the cover. Fold it into any of the three planes.
export function perimeter(width, height, radius, fold) {
  const points = [];
  for (let i = 0; i < 4; i++) {
    const x = (i === 0 || i === 3 ? 1 : -1) * (width / 2 - radius);
    const y = (i < 2 ? 1 : -1) * (height / 2 - radius);
    for (let j = 0; j <= 5; j++) {
      const a = (i + j / 5) * PI / 2;
      points.push(fold(x + radius * cos(a), y + radius * sin(a)));
    }
    const steps = Math.ceil(2 * abs(i % 2 ? y : x) / 0.018);
    for (let j = 1; j < steps; j++) {
      const t = 1 - 2 * j / steps;
      points.push(i % 2 ? fold(Math.sign(x) * width / 2, y * t) : fold(x * t, Math.sign(y) * height / 2));
    }
  }
  return points;
}

// A loose knife-edge cushion. Gather the ticking against the seam, pressing
// down at the lower corners and allowing the middle to bow away from the back.
export function cushion(k, parent, cloth, size, at, rotation, curve = 0) {
  const [w, h] = size;
  const r = 0.024;
  const phase = at[0] * 19 + at[2] * 8;
  function fill(p) {
    const u = 2 * p.x / w, v = 2 * p.y / h;
    const a = Math.max(0, 1 - u * u), b = Math.max(0, 1 - v * v);
    const edge = Math.exp(-4.4 * a), hem = Math.exp(-5 * b);
    const fold = edge * (0.5 + 0.5 * sin(28 * v + 3 * sin(8 * v + phase) + a * 6)) ** 4
      + hem * (0.5 + 0.5 * cos(24 * u - 2 * cos(9 * u) + b * 7 - phase)) ** 4;
    p.z *= 0.195 + 1.19 * (a * b) ** 0.48 - 0.15 * fold;
    // Gravity gathers excess fabric above the bottom seam. Let one
    // shoulder relax against the arm without moving the corner points.
    const crease = Math.exp(-((v + .69 - .09 * sin(4 * u + phase)) ** 2) / .012) * a;
    p.z -= .008 * crease * Math.sign(p.z) * Math.min(1, abs(p.z) / .024);
    p.y -= .012 * a * Math.max(0, v) * (1 + sin(3 * u + phase));
    p.z += curve * u * u + 0.006 * cos(4 * u + phase) * v + 0.004 * sin(6 * v + phase) * u;
    p.x *= 1 - 0.058 * b + 0.009 * fold;
    p.y *= 1 - 0.067 * a + 0.015 * sin(4 * u + phase) * a + 0.012 * fold;
    p.y += 0.009 * Math.max(0, -v) ** 4;
    return 0.99 - 0.26 * fold - 0.1 * crease - 0.42 * Math.max(0, -v) ** 4 - 0.06 * (hem + edge);
  }
  const cover = k.mesh(parent, cloth, padded(size, r, [30, 30, 2], fill), at);
  cover.rotation.set(...rotation, "YXZ");
  const path = perimeter(w, h, r, (x, y) => {
    const p = new T.Vector3(x, y, 0);
    fill(p);
    return p;
  });
  welt(k, cover, cloth, path, 0.0019, true);
  return cover;
}

// Both Serena pieces are cut from the same stone. Unfold the veins down
// the four sawn faces, leaving the kit's cached geometry untouched.
export function serenaTop(k, table, colour, size, at, radius) {
  const marble = k.mat("marble", colour).clone();
  marble.roughness = .145;
  const slab = k.box(table, marble, size, at, radius);
  slab.geometry = slab.geometry.clone();
  const { position, normal, uv } = slab.geometry.attributes;
  for (let i = 0; i < position.count; i++) {
    // Eased top arris over a longer under-bevel. The top, apron and
    // upright caps keep their measured heights and clearances.
    const under = Math.max(0, -position.getY(i) - size[1] / 2 + radius);
    const bevel = .75 * under;
    position.setX(i, position.getX(i) - bevel * Math.sign(position.getX(i)));
    position.setZ(i, position.getZ(i) - bevel * Math.sign(position.getZ(i)));
    const drop = size[1] / 2 - position.getY(i);
    const x = position.getX(i) + drop * normal.getX(i);
    const z = position.getZ(i) + drop * normal.getZ(i);
    uv.setXY(i, 0.28 + z + 0.12 * x, 0.5 - x + 0.12 * z);
  }
  smoothNormals(slab.geometry);
}
