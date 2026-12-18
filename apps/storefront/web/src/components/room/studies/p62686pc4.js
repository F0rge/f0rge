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
  const shade = new T.BufferAttribute(new Float32Array(position.count * 3), 3);
  const roll = .0032;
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
    // Continue the hide over the rolled seam, with a darker cut edge where
    // each drawer turns back toward the cabinet lining.
    const tone = .28 + .72 * Math.max(0, point.z) ** 2;
    shade.setXYZ(i, tone, tone, tone);
    uv.setXY(i, a * radius, y);
  }
  geometry.setAttribute("color", shade);
  return geometry;
}

// A ridge through each short stitch catches light from the side. Bury its
// two ends in the leather and keep the whole row in the same mesh.
function stitching(angle, height) {
  const vertices = [];
  const indices = [];
  const x = angle * radius / 2 - .008;
  const y = height / 2 - .008;
  function row(u, v, length, horizontal) {
    const count = Math.round(length / .0048);
    const step = length / count;
    const width = .00058;
    const run = step * .39;
    const corners = [[-run, 0], [0, -width], [run, 0], [0, width], [0, 0]];
    for (let i = 0; i < count; i++) {
      const t = (i + .5) * step;
      const a = (u + (horizontal ? t : 0)) / radius;
      const b = v + (horizontal ? 0 : t);
      const n = vertices.length / 3;
      for (const [along, cross] of corners) {
        const theta = a + (horizontal ? along : -cross) / radius;
        const y = b + (horizontal ? cross : along);
        const r = radius + (along ? -.0003 : cross ? .00004 : .00055);
        vertices.push(r * Math.sin(theta), y, r * Math.cos(theta));
      }
      for (let j = 0; j < 4; j++) indices.push(n + j, n + (j + 1) % 4, n + 4);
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
  const stone = k.mat("matte", "#faf8f3").clone();
  stone.roughness = .19;
  const size = 512;
  const pixels = new Uint8Array(size * size * 4);
  let seed = 62728;
  for (let i = 0; i < size * size; i++) {
    const z = i % size / size - .5, x = Math.floor(i / size) / size - .5;
    seed = (1664525 * seed + 1013904223) >>> 0;
    const grain = seed / 4294967296 - .5;
    const bend = .017 * Math.sin(z * 22 + x * 5) + .005 * Math.sin(z * 87 + x * 17)
      + .002 * Math.cos(z * 197 + x * 11) + grain * .005;
    const seam = x + .65 * z - .145 + bend;
    const split = seam + .018 * Math.sin(z * 11) + bend;
    const branch = x - .57 * z - .145 + bend;
    const vein = 85 * Math.exp(-Math.abs(seam) * 240) + 52 * Math.exp(-Math.abs(split) * 285)
      + (z > 0 ? 39 * Math.exp(-Math.abs(branch) * 340) : 0);
    // A soft contact band inside the proud rim helps read the stone recess.
    const rim = Math.max(0, 1 - 25 * (.5 - Math.hypot(x, z)));
    const shadow = 74 * Math.min(1, rim) ** 2 + 33 * Math.exp(-Math.abs(seam) * 34);
    const tone = Math.max(0, 248 + grain * 11 - vein * (1.2 + grain * .6) - shadow);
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
  const leather = k.mat("leather", "#d9c9b5").clone();
  leather.vertexColors = true;
  const thread = k.mat("matte", "#927961");
  const lining = k.mat("matte", "#392e28");
  const bronze = k.mat("brass", "#d4ae79").clone();
  bronze.metalness = .72;
  const recess = k.mat("matte", "#241a12");
  k.cylinder(g, lining, .217, .211, .007, [0, .0035, 0], 96);
  k.cylinder(g, lining, .2354, .2354, .465, [0, .2385, 0], 112);
  // A small eased edge on the stone picks up the light inside the
  // stitched rim. The top stays six millimetres below the leather.
  const stone = new T.CylinderGeometry(.2345, .2345, .009, 112, 2);
  const { position, normal, uv } = stone.attributes;
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), z = position.getZ(i);
    if (position.getY(i) > .004) {
      position.setXYZ(i, x * .993, .0045, z * .993);
      normal.setXYZ(i, 0, 1, 0);
    } else if (position.getY(i) === 0) position.setY(i, .0028);
    uv.setXY(i, .5 + z / .469, .5 + x / .469);
  }
  k.mesh(g, inset(k), stone, [0, .4695, 0]);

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
  k.box(drawer, bronze, [.016, .054, .0028], [0, 0, .2456], .0013);
  k.box(drawer, recess, [.012, .049, .0014], [0, 0, .247], .0006);
  // The tab pivots at the top. Ease out its bottom edge so a finger can
  // lift it from the dark recess, leaving a glint on the polished return.
  const tab = new T.Shape();
  tab.moveTo(-.001, .019);
  tab.lineTo(.001, .019);
  tab.lineTo(.002, -.012);
  tab.quadraticCurveTo(.002, -.017, .004, -.018);
  tab.lineTo(.003, -.020);
  tab.quadraticCurveTo(0, -.019, 0, -.012);
  const handle = new T.ExtrudeGeometry(tab, {
    depth: .0075, bevelSize: .00035, bevelThickness: .00035, bevelSegments: 2, curveSegments: 4,
  });
  k.mesh(drawer, bronze, handle, [.00375, 0, .249]).rotation.y = -Math.PI / 2;
  k.rod(drawer, bronze, [-.0055, .019, .249], [.0055, .019, .249], .00175, 16);
  for (const y of [.084, .243, .402]) {
    const face = drawer.clone();
    face.position.y = y;
    g.add(face);
  }
  return g;
}
