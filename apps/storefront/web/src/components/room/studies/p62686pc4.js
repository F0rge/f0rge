import * as T from "three";
import { simone } from "./p62687pc4.js";

// P62686PC4 Antique Gold. Both Simone finishes share the same king frame.
export function main(k) {
  return simone(k, "#926403");
}

const radius = .245;
const thickness = .01;

// Form a padded leather panel flat, then wrap it onto the cylinder. Reserve
// three subdivisions at each edge for the roll into the adjoining joint.
function wrap(angle, height) {
  const width = angle * radius;
  const segments = Math.ceil(width / .013) + 6;
  const geometry = new T.BoxGeometry(2, 2, 2, segments, 7, 7);
  const { position, normal, uv } = geometry.attributes;
  const roll = .0024;
  const core = new T.Vector3(width, height, thickness).multiplyScalar(.5).subScalar(roll);
  const min = core.clone().negate();
  const point = new T.Vector3();
  const nearest = new T.Vector3();

  function spread(u, half, count) {
    const n = Math.round((1 - Math.abs(u)) * count / 2);
    return n < 3
      ? Math.sign(u) * (half + roll * (1 - n / 3))
      : u * half * count / (count - 6);
  }

  for (let i = 0; i < position.count; i++) {
    point.set(
      spread(position.getX(i), core.x, segments),
      spread(position.getY(i), core.y, 7),
      spread(position.getZ(i), core.z, 7),
    );
    nearest.copy(point).clamp(min, core);
    point.sub(nearest).normalize();
    const r = radius - thickness / 2 + nearest.z + roll * point.z;
    const a = (nearest.x + roll * point.x) / radius;
    const y = nearest.y + roll * point.y;
    const s = Math.sin(a), c = Math.cos(a);
    position.setXYZ(i, r * s, y, r * c);
    normal.setXYZ(i, point.x * c + point.z * s, point.y, point.z * c - point.x * s);
    uv.setXY(i, a * radius * 2, y * 2);
  }
  return geometry;
}

// One mesh per panel for the short, inset stitches around its perimeter.
function stitching(angle, height) {
  const vertices = [];
  const indices = [];
  const x = angle * radius / 2 - .008;
  const y = height / 2 - .008;
  const r = radius + .00018;
  function row(u, v, length, horizontal) {
    const count = Math.round(length / .0048);
    const step = length / count;
    const w = horizontal ? step * .39 : .00042;
    const h = horizontal ? .00042 : step * .39;
    for (let i = 0; i < count; i++) {
      const t = (i + .5) * step;
      const a = (u + (horizontal ? t : 0)) / radius;
      const b = v + (horizontal ? 0 : t);
      const n = vertices.length / 3;
      for (const [da, dy] of [[-w, -h], [w, -h], [w, h], [-w, h]]) {
        const theta = a + da / radius;
        vertices.push(r * Math.sin(theta), b + dy, r * Math.cos(theta));
      }
      indices.push(n, n + 1, n + 2, n, n + 2, n + 3);
    }
  }
  for (const side of [-1, 1]) {
    row(-x, side * y, 2 * x, true);
    row(side * x, -y, 2 * y, false);
  }
  const geo = new T.BufferGeometry();
  geo.setAttribute("position", new T.Float32BufferAttribute(vertices, 3));
  geo.setIndex(indices);
  geo.computeVertexNormals();
  return geo;
}

// The stone inset has a single forked mineral seam. The cylinder cap's
// horizontal UV axis runs towards the front, its vertical axis to the right.
function inset(k) {
  const stone = k.mat("matte", "#fffefe").clone();
  stone.roughness = .19;
  const size = 512;
  const pixels = new Uint8Array(size * size * 4);
  let seed = 62728;
  for (let i = 0; i < size * size; i++) {
    const z = i % size / size - .5, x = Math.floor(i / size) / size - .5;
    seed = (1664525 * seed + 1013904223) >>> 0;
    const grain = seed / 4294967296 - .5;
    const bend = .006 * Math.sin(z * 32) + .002 * Math.sin(z * 97 + x * 17) + grain * .003;
    const seam = x + .65 * z - .145 + bend;
    const split = seam + .018 * Math.sin(z * 11) + bend;
    const branch = x - .57 * z - .145 + bend;
    const vein = 85 * Math.exp(-Math.abs(seam) * 240) + 52 * Math.exp(-Math.abs(split) * 285)
      + (z > 0 ? 39 * Math.exp(-Math.abs(branch) * 340) : 0);
    const tone = 249 + grain * 7 - vein * (1 + grain * .6);
    pixels[4 * i] = pixels[4 * i + 1] = pixels[4 * i + 2] = tone;
    pixels[4 * i + 3] = 255;
  }
  const map = new T.DataTexture(pixels, size, size);
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.generateMipmaps = true;
  map.needsUpdate = true;
  stone.map = map;
  return stone;
}

// P62728 Antoinette. The leather rim stands 6 mm above the veined inset.
export function accent(k) {
  const g = k.group();
  const leather = k.mat("leather", "#d9c9b5");
  const thread = k.mat("matte", "#806b57");
  const lining = k.mat("matte", "#392e28");
  const bronze = k.mat("brass", "#c5a479").clone();
  bronze.metalness = .72;
  const recess = k.mat("matte", "#241a12");
  k.cylinder(g, lining, .217, .217, .007, [0, .0035, 0], 96);
  k.cylinder(g, lining, .2354, .2354, .465, [0, .2385, 0], 112);
  k.cylinder(g, inset(k), .2345, .2345, .009, [0, .4695, 0], 112);

  function panel(angle, height) {
    const p = k.group();
    k.mesh(p, leather, wrap(angle, height));
    k.mesh(p, thread, stitching(angle, height));
    return p;
  }
  const opening = 1.76;
  const back = panel(2 * Math.PI - opening, .474);
  back.rotation.y = Math.PI;
  back.position.y = .243;
  g.add(back);

  const drawer = panel(opening - .009, .156);
  k.box(drawer, bronze, [.015, .052, .002], [0, 0, .2454], .0009);
  k.box(drawer, recess, [.0105, .047, .001], [0, 0, .2466], .0004);
  k.box(drawer, bronze, [.007, .040, .002], [0, 0, .2476], .0009);
  for (const y of [.084, .243, .402]) {
    const face = drawer.clone();
    face.position.y = y;
    g.add(face);
  }
  return g;
}
