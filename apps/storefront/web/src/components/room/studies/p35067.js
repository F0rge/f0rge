import * as T from "three";
import { finishChair } from "./dining.js";

// P35067. Three square beams intersect at right angles. The cube diagonal
// points up, so each of the six tips has the same horizontal cut.
// Dimensions are estimated from the catalogue photography.
const halfWidth = .034;
const height = .73;
const land = height / 2 - .001;
const radius = .004;

function beamArm() {
  // Start with the inset faces of the arm along +X. Clip the outside
  // corner to form the small triangular land visible on each foot.
  const a = halfWidth + radius;
  const b = .595 - radius;
  const r = halfWidth - radius;
  const cut = b + 2 * r - (land - radius) * Math.sqrt(3);
  const corners = [
    [a, -r, -r], [a, r, -r], [a, r, r], [a, -r, r],
    [b, -r, -r], [b, r, -r], [b, r, r - cut], [b, r - cut, r],
    [b, -r, r], [b - cut, r, r],
  ].map((xyz) => new T.Vector3(...xyz));
  const faces = [
    [0, 3, 2, 1], [4, 5, 6, 7, 8],
    [0, 4, 8, 3], [1, 2, 9, 6, 5],
    [0, 1, 5, 4], [3, 8, 7, 9, 2], [6, 9, 7],
  ];
  const positions = [];
  const normals = [];
  const edges = new Map();
  const adjacent = corners.map(() => []);
  const steps = 5;
  function vertex(i, n) {
    return { point: corners[i].clone().addScaledVector(n, radius), n };
  }
  function triangle(p, q, s) {
    const normal = new T.Triangle(p.point, q.point, s.point).getNormal(new T.Vector3());
    for (const v of normal.dot(p.n) < 0 ? [p, s, q] : [p, q, s]) {
      positions.push(...v.point.toArray());
      normals.push(...v.n.toArray());
    }
  }

  // Flat faces stay perfectly planar for reflections. Each pair of
  // neighbouring faces also defines one narrow rolled edge.
  for (const face of faces) {
    const [p, q, s] = face.map((i) => corners[i]);
    const n = new T.Triangle(p, q, s).getNormal(new T.Vector3());
    for (let j = 2; j < face.length; j++) {
      triangle(vertex(face[0], n), vertex(face[j - 1], n), vertex(face[j], n));
    }
    face.forEach((i, j) => {
      adjacent[i].push(n);
      const next = face[(j + 1) % face.length];
      const key = Math.min(i, next) * corners.length + Math.max(i, next);
      const other = edges.get(key);
      if (!other) {
        edges.set(key, n);
        return;
      }
      let prev = other;
      for (let t = 1; t <= steps; t++) {
        const curr = other.clone().lerp(n, t / steps).normalize();
        triangle(vertex(i, prev), vertex(next, prev), vertex(i, curr));
        triangle(vertex(i, curr), vertex(next, prev), vertex(next, curr));
        prev = curr;
      }
    });
  }

  // Spherical corners meet the rolls with matching tangents.
  adjacent.forEach(([u, v, w], i) => {
    const patch = (x, y) => vertex(i, u.clone().multiplyScalar(steps - x - y)
      .addScaledVector(v, x).addScaledVector(w, y).normalize());
    for (let x = 0; x < steps; x++) {
      for (let y = 0; x + y < steps; y++) {
        triangle(patch(x, y), patch(x + 1, y), patch(x, y + 1));
        if (x + y + 1 < steps) {
          triangle(patch(x + 1, y), patch(x + 1, y + 1), patch(x, y + 1));
        }
      }
    }
  });
  const geometry = new T.BufferGeometry();
  geometry.setAttribute("position", new T.Float32BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new T.Float32BufferAttribute(normals, 3));

  // The polished tube ends in a satin cap just inside the rolled perimeter.
  // Use the very same diagonal cut as the foot, leaving the contact face flat.
  const outline = new T.Shape();
  for (const i of faces[1]) {
    const { y, z } = corners[i];
    if (i === 4) outline.moveTo(-z, y);
    else outline.lineTo(-z, y);
  }
  outline.closePath();
  const cap = new T.ExtrudeGeometry(outline, {
    depth: .00035, bevelThickness: .00028, bevelSize: .00028, bevelSegments: 2,
  }).rotateY(Math.PI / 2).translate(b + radius - .0003, 0, 0);
  // A second, inset face leaves the rolled cap visible at the perimeter.
  const inset = cap.clone().scale(1, .9, .9).translate(.00065, 0, 0);
  const centre = new T.Triangle(...faces[6].map(i => corners[i])).getMidpoint(new T.Vector3());
  centre.addScaledVector(new T.Vector3(1, 1, 1).normalize(), radius);
  return { geometry, cap, inset, centre };
}

export function main(k) {
  const base = k.group();
  const chrome = k.mat("chrome", "#f7f8fa");
  const steel = k.mat("metal", "#bfc1c3");
  const socket = k.mat("matte", "#252629");
  const hub = k.group(base);
  const diagonal = new T.Vector3(1, 1, 1).normalize();
  hub.position.y = height / 2;
  hub.quaternion.setFromUnitVectors(diagonal, new T.Vector3(0, 1, 0));
  hub.rotateOnWorldAxis(new T.Vector3(0, 1, 0), -Math.PI / 4);

  const { geometry, cap, inset, centre } = beamArm();
  const satin = k.mat("metal", "#e4e6e9");
  function arm(group) {
    k.mesh(group, chrome, geometry);
    k.mesh(group, steel, cap);
    k.mesh(group, satin, inset);
    // A close-fitting sleeve at the hub catches light around all four
    // faces without breaking the long reflection on the rest of the arm.
    k.box(group, satin, [.008, .069, .069], [.0395, 0, 0], .0015);
  }
  k.box(hub, satin, Array(3).fill(2 * halfWidth), [0, 0, 0], .001);
  for (let i = 0; i < 3; i++) {
    const pair = k.group(hub);
    pair.quaternion.setFromAxisAngle(diagonal, i * Math.PI * 2 / 3);
    arm(pair);
    const foot = k.group(pair);
    foot.quaternion.setFromAxisAngle(new T.Vector3(0, 1, -1).normalize(), Math.PI);
    arm(foot);

    // The triangular land is horizontal in world space. Keep the centre
    // and radius inside its three edges, clear of the polished bevels.
    const pad = k.group(foot);
    pad.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), diagonal);
    pad.position.copy(centre).addScaledVector(diagonal, .001);
    const rest = pad.clone();
    pair.add(rest);
    k.cylinder(rest, satin, .006, .007, .0013, [0, -.00065, 0], 20);
    k.cylinder(pad, socket, .006, .007, .001, [0, -.0005, 0], 20);
    // Small socket fastener and washer under the joint.
    k.cylinder(foot, satin, .009, .01, .001, [.071, halfWidth, 0], 32);
    k.cylinder(foot, socket, .0076, .0076, .0006, [.071, halfWidth + .0005, 0], 32);
    k.cylinder(foot, steel, .0057, .007, .0016, [.071, halfWidth + .001, 0], 32);
    k.cylinder(foot, socket, .0025, .0025, .0005, [.071, halfWidth + .0019, 0], 6);
  }
  return finishChair(k, base);
}
