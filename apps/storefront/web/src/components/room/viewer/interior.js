import * as T from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { random, softShadow, surface } from "./materials.js";

const pi = Math.PI;
const vec = (...a) => new T.Vector3(...a);
const cube = new T.BoxGeometry();
function add(parent, obj, x, y, z, turn = 0) {
  if (obj.isGroup) obj.userData.fine = parent.userData.fine;
  parent.add(obj);
  obj.position.set(x, y, z);
  obj.rotation.y = turn;
  return obj;
}
function mesh(g, geo, mat, x, y, z, turn) {
  const o = add(g, new T.Mesh(geo, mat), x, y, z, turn);
  o.castShadow = !mat.transparent && !mat.isMeshBasicMaterial;
  o.receiveShadow = !mat.isMeshBasicMaterial;
  return o;
}
function block(g, m, x, y, z, w, h, d, turn = 0) {
  const o = mesh(g, cube, m, x, y, z, turn);
  o.scale.set(w, h, d);
  return o;
}
function cylinder(g, m, x, y, z, r, h, top = r, segments = g.userData.fine ? 32 : 20) {
  return mesh(g, new T.CylinderGeometry(top, r, h, segments), m, x, y, z);
}
function lathe(g, m, x, y, z, r, h, p, foreground) {
  // Retain full profile detail on the coffee table. Adapt background vessels
  // to their diameter so the largest chord is within 1 mm of the curved rim.
  const sides = g.userData.fine ? 64 : foreground ? 48 : 4 * Math.ceil(pi / (4 * Math.acos(1 - 0.001 / r)));
  const control = p.map(([a, b]) => new T.Vector3(a * r, b * h, 0));
  const curve = new T.CatmullRomCurve3(control, false, "catmullrom", 0.23);
  const profile = curve
    .getPoints((foreground || g.userData.fine ? 4 : 2) * (p.length - 1))
    .map((v) => new T.Vector2(Math.max(0, v.x), Math.max(0, v.y)));
  return mesh(g, new T.LatheGeometry(profile, sides), m, x, y, z);
}
function shadow(g, x, y, z, w, d, a, blur = 29, circular = false) {
  const map = softShadow(320, 320, blur, circular ? 160 : 28);
  const m = new T.MeshBasicMaterial({
    color: "#200f06",
    map,
    opacity: a,
    depthWrite: false,
    transparent: true,
  });
  const o = mesh(g, new T.PlaneGeometry(w * 1.6, d * 1.6), m, x, y, z);
  o.rotation.x = -pi / 2;
  o.renderOrder = 1;
  return o;
}
// Group static architectural elements by finish to limit draw calls.
function batch(g) {
  g.updateMatrixWorld(true);
  const local = g.matrixWorld.clone().invert(),
    buckets = new Map();
  g.traverse((o) => {
    if (!o.isMesh || o.isInstancedMesh || o.material.transparent) return;
    if (!buckets.has(o.material)) buckets.set(o.material, []);
    buckets.get(o.material).push(o);
  });
  for (const [mat, items] of buckets) {
    if (items.length < 2) continue;
    const geos = items.map((o) => {
      // Keep the shared vertices of the indexed primitives and curved profiles.
      const geo = o.geometry.clone();
      geo.applyMatrix4(local.clone().multiply(o.matrixWorld));
      o.removeFromParent();
      return geo;
    });
    mesh(g, mergeGeometries(geos), mat, 0, 0, 0);
    geos.forEach((geo) => geo.dispose());
  }
}
function molding(g, m, x, y, z, w, h, s) {
  for (const k of [-1, 1]) {
    block(g, m, x + (k * w) / 2, y, z, s, h + s, s);
    block(g, m, x, y + (k * h) / 2, z, w, s, s);
  }
}
function fabric(g, mat, x, width, z, folds, r) {
  // Most curvature is horizontal. The vertical drape varies slowly.
  const geo = new T.PlaneGeometry(width, 3.54, folds * 12, g.userData.fine ? 18 : 5);
  const pos = geo.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const u = pos.getX(i) / width + 0.5,
      v = pos.getY(i) / 3.54 + 0.5;
    const a = 2 * pi * folds * u + 0.8 * Math.sin(u * 19 + 0.3 * v) + 0.45 * (1 - v);
    pos.setXYZ(
      i,
      pos.getX(i) * (1 + 0.05 * (1 - v)),
      pos.getY(i) + 0.01 * Math.sin(u * 43) * (1 - v),
      (Math.cos(a) + 0.21 * Math.cos(2 * a + 0.41) + 0.23 * Math.cos(0.57 * a)) * r * (1.15 - 0.34 * v),
    );
  }
  geo.computeVertexNormals();
  const o = mesh(g, geo, mat, x, 1.79, z);
  o.castShadow = false;
  return o;
}
function windows(g, m) {
  block(g, m.outside, 0, 1.83, -0.18, 7.8, 3.66, 0.02);
  for (const k of [-1, 1]) {
    block(g, m.wall, k * 3.48, 1.82, -0.075, 0.64, 3.64, 0.15);
    fabric(g, m.curtain, k * 3.04, 1.34, 0.31, 8, 0.098);
    fabric(g, m.sheer, k * 1.4, 2.85, 0.145, 17, 0.039);
    block(g, m.darkWood, k * 3.1, 1.78, 0, 0.07, 3.56, 0.16);
  }
  for (let i = -3; i <= 3; i++) {
    block(g, m.bronze, i * 0.81, 1.78, 0.01, i === 0 ? 0.074 : 0.033, 3.56, 0.055);
  }
  for (const y of [0.08, 0.95, 2.69, 3.48]) block(g, m.bronze, 0, y, 0.01, 6.35, 0.043, 0.07);
  block(g, m.stone, 0, 0.048, 0, 6.5, 0.096, 0.2);
  block(g, m.panel, 0, 3.55, 0.19, 7.6, 0.19, 0.61);
}
function vase(g, m, x, y, z, r, h, foreground = false) {
  lathe(
    g,
    m,
    x,
    y,
    z,
    r,
    h,
    [
      [0, 0],
      [0.57, 0],
      [0.8, 0.07],
      [0.96, 0.28],
      [1, 0.55],
      [0.95, 0.68],
      [0.74, 0.79],
      [0.47, 0.84],
      [0.45, 0.99],
      [0.39, 1],
      [0.39, 0.83],
      [0, 0.67],
    ],
    foreground,
  );
}
function bowl(g, m, x, y, z, r, foreground = false) {
  lathe(
    g,
    m,
    x,
    y,
    z,
    r,
    r * 0.49,
    [
      [0, 0],
      [0.3, 0],
      [0.34, 0.09],
      [0.66, 0.25],
      [0.87, 0.5],
      [1, 1],
      [0.95, 1],
      [0.8, 0.53],
      [0.57, 0.35],
      [0, 0.31],
    ],
    foreground,
  );
}
function book(g, m, x, y, z, w, h, d, cover) {
  const t = 0.003;
  block(g, m.pages, x, y, z, w - 0.006, h - 2 * t, d - 0.005);
  block(g, cover === m.ink ? m.bindingDark : m.bindingLight, x, y, z + d / 2, w, h, t);
  for (const k of [-1, 1]) block(g, cover, x, y + (k * (h - t)) / 2, z, w, t, d);
}
function shelves(g, m, size, cols) {
  const { rand } = m;
  const w = size / cols;
  block(g, m.darkWood, 0, 1.81, 0.03, size, 3.62, 0.08);
  block(g, m.darkWood, 0, 0.024, 0.2, size, 0.048, 0.36);
  for (let i = 0; i <= cols; i++) {
    const x = i * w - size / 2;
    block(g, m.darkWood, x, 1.79, 0.215, 0.076, 3.58, 0.42);
    block(g, m.brass, x, 1.82, 0.429, 0.016, 3.48, 0.018);
    if (i === cols) break;
    for (const k of [0.25, 0.75]) {
      block(g, m.darkWood, x + k * w, 0.375, 0.235, w / 2 - 0.012, 0.69, 0.36);
      block(g, m.brass, x + k * w, 0.649, 0.424, 0.105, 0.009, 0.021);
    }
    for (let j = 0; j < 5; j++) {
      const y = 0.75 + j * 0.557,
        mid = x + w / 2;
      block(g, m.darkWood, mid, y, 0.216, w - 0.02, 0.044, 0.427);
      block(g, m.shelf, mid, y + 0.278, 0.083, w - 0.03, 0.516, 0.025);
      block(g, m.glow, mid, y + 0.524, 0.32, w - 0.07, 0.007, 0.015);
      const code = (i * 2 + j * 3 + cols) % 7;
      if (code === 0) {
        bowl(g, m.ceramic, mid, y + 0.022, 0.26, 0.162);
        continue;
      }
      if (code === 1) {
        vase(g, m.ink, mid + 0.06, y + 0.022, 0.25, 0.109, 0.31);
        vase(g, m.walnut, mid - 0.109, y + 0.022, 0.293, 0.074, 0.189);
        continue;
      }
      if (code === 2 || code === 4) {
        const offset = (rand() - 0.5) * 0.51;
        const stack = code === 4 ? 3 : 2;
        for (let l = 0; l < stack; l++)
          book(
            g,
            m,
            mid + offset + (rand() - 0.5) * 0.052,
            y + 0.05 + l * 0.056,
            0.266,
            0.353 - l * 0.021,
            0.055,
            0.25,
            l % 2 === 0 ? m.ink : m.panel,
          );
        if (code === 4) bowl(g, m.brass, mid + offset + 0.02, y + 0.19, 0.25, 0.094);
        if (code === 2) vase(g, m.ceramic, mid + (offset > 0 ? -0.31 : 0.31), y + 0.022, 0.257, 0.124, 0.258);
        continue;
      }
      let bx = x + 0.062 + (w - 0.57) * rand();
      const bindings = [m.ceramic, m.ink, m.stone, m.panel, m.walnut, m.bronze];
      const count = 7 + Math.floor(rand() * 7);
      for (let n = 0; n < count; n++) {
        const bw = 0.022 + rand() * 0.026,
          bh = 0.183 + rand() * 0.16;
        block(
          g,
          bindings[Math.floor(rand() * bindings.length)],
          bx + bw / 2,
          y + 0.023 + bh / 2,
          0.27,
          bw - 0.002,
          bh,
          0.218,
        );
        for (const yc of [0.09, 0.12, 0.74 + rand() * 0.16])
          block(g, m.brass, bx + bw / 2, y + 0.023 + bh * yc, 0.38, bw - 0.004, 0.002, 0.003);
        bx += bw;
      }
    }
  }
  block(g, m.walnut, 0, 3.53, 0.22, size + 0.04, 0.135, 0.45);
}
function plaster(g, m, w) {
  block(g, m.wall, 0, 1.83, -0.08, w, 3.66, 0.16);
  block(g, m.trim, 0, 0.08, 0.019, w, 0.16, 0.038);
  block(g, m.panel, 0, 0.19, 0.014, w, 0.023, 0.028);
  for (const [y, h, d] of [
    [3.3, 0.019, 0.027],
    [3.42, 0.05, 0.09],
    [3.478, 0.07, 0.155],
    [3.57, 0.11, 0.235],
  ]) {
    block(g, m.trim, 0, y, d / 2, w, h, d);
  }
}
function sconce(g, m, x) {
  block(g, m.bronze, x, 1.77, 0.061, 0.092, 0.35, 0.1);
  cylinder(g, m.glow, x, 1.81, 0.151, 0.038, 0.49);
  for (const k of [-1, 1]) cylinder(g, m.brass, x, 1.81 + k * 0.253, 0.151, 0.042, 0.024);
  const lamp = add(g, new T.PointLight(0xffbd71, 0.39, 1.82, 1.6), x, 1.9, 0.26);
  lamp.userData.sconce = true;
}
function salon(g, m) {
  plaster(g, m, 8.4);
  const shelf = add(g, new T.Group(), -2.85, 0, 0);
  shelves(shelf, m, 2.7, 2);
  const cx = 0.57;
  molding(g, m.panel, cx, 1.754, 0.014, 3.42, 2.78, 0.028);
  molding(g, m.panel, cx, 1.754, 0.009, 3.31, 2.67, 0.016);
  block(g, m.bronze, cx, 1.84, 0.041, 2.51, 1.34, 0.078);
  block(g, m.art, cx, 1.84, 0.085, 2.454, 1.292, 0.014);
  molding(g, m.brass, cx, 1.84, 0.088, 2.485, 1.325, 0.015);
  for (const x of [-1.365, 2.55]) sconce(g, m, x);
  molding(g, m.panel, 3.25, 1.745, 0.014, 0.91, 2.8, 0.022);
}
function library(g, m) {
  plaster(g, m, 7.6);
  shelves(add(g, new T.Group(), 0.62, 0, 0), m, 4.8, 4);
  for (const x of [-2.49, -3.38]) molding(g, m.panel, x, 1.76, 0.013, 0.72, 2.78, 0.028);
}
function hearth(g, m) {
  plaster(g, m, 8.4);
  for (const k of [-1, 1]) {
    molding(g, m.panel, k * 2.35, 1.77, 0.014, 1.87, 2.77, 0.03);
    sconce(g, m, k * 2.35);
    block(g, m.darkWood, k * 0.75, 0.56, 0.204, 0.235, 1.12, 0.41);
    block(g, m.bronze, k * 0.649, 0.56, 0.415, 0.04, 1.12, 0.04);
  }
  block(g, m.ink, 0, 0.565, 0.078, 1.35, 1.13, 0.14);
  block(g, m.darkWood, 0, 1.13, 0.206, 1.82, 0.18, 0.42);
  block(g, m.walnut, 0, 1.24, 0.244, 1.98, 0.077, 0.494);
  block(g, m.ink, 0, 0.051, 0.37, 1.98, 0.102, 0.744);
  const outer = cylinder(g, m.brass, 0, 2.23, 0.047, 0.713, 0.09, undefined, 96);
  outer.rotation.x = pi / 2;
  const mirror = cylinder(g, m.chrome, 0, 2.23, 0.099, 0.687, 0.016, undefined, 96);
  mirror.rotation.x = pi / 2;
  vase(g, m.ceramic, -0.661, 1.279, 0.27, 0.112, 0.32);
  bowl(g, m.brass, 0.635, 1.279, 0.27, 0.145);
}
function branch(g, m, a, b, r) {
  const dir = b.clone().sub(a),
    center = a.clone().add(b).multiplyScalar(0.5);
  const twig = cylinder(
    g,
    m,
    ...center.toArray(),
    r,
    dir.length(),
    r * 0.56,
    !g.userData.fine && r < 0.004 ? 4 : 6,
  );
  twig.quaternion.setFromUnitVectors(vec(0, 1, 0), dir.normalize());
}
function olive(g, m, sprig = false) {
  const { rand } = m;
  const colors = ["#414621", "#707140", "#939045", "#606136", "#373b21"].map((c) => new T.Color(c));
  const geo = new T.PlaneGeometry(1, 1, 2, 4),
    p = geo.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const x = p.getX(i),
      y = p.getY(i);
    p.setXYZ(i, x * Math.cos(y * 3.1), y, 0.65 * y * y + 0.1 * Math.abs(x));
  }
  // The two tips taper to a single point. Reuse this one folded leaf for
  // every instance, preserving the original seeded colours and transforms.
  if (!g.userData.fine)
    geo.setIndex([1, 3, 4, 1, 4, 5, ...geo.index.array.slice(12, -12), 9, 13, 10, 10, 13, 11]);
  geo.computeVertexNormals();
  const [stems, branches, twigs, leaves] = sprig ? [2, 3, 4, 5] : [4, 6, 8, 9];
  const foliage = new T.InstancedMesh(
    geo,
    surface("#ffffff", 0.87, 0, { side: T.DoubleSide }),
    stems * branches * twigs * leaves,
  );
  foliage.castShadow = foliage.receiveShadow = true;
  g.add(foliage);
  const leaf = new T.Object3D();
  let index = 0;
  if (!sprig) vase(g, m.stone, 0, 0, 0, 0.269, 0.53);
  for (let i = 0; i < stems; i++) {
    const a = vec(0, 0.39, 0),
      b = vec((i - 1.6) * 0.16, (sprig ? 0.36 : 0.92) + rand() * 0.6, rand() * 0.35 - 0.175);
    const bend = a
      .clone()
      .lerp(b, 0.38)
      .add(vec(-0.062, 0.018, 0.036));
    branch(g, m.darkWood, a, bend, sprig ? 0.008 : 0.022);
    branch(g, m.darkWood, bend, b, sprig ? 0.006 : 0.014);
    for (let j = 0; j < branches; j++) {
      const t = rand() * 2 * pi,
        l = 0.2 + rand() * 0.395;
      const end = b.clone().add(vec(l * Math.cos(t), 0.27 + rand() * 0.66, l * Math.sin(t)));
      branch(g, m.darkWood, b, end, 0.008);
      for (let k = 0; k < twigs; k++) {
        const src = b.clone().lerp(end, rand() * 0.8 + 0.17),
          ang = rand() * pi * 2;
        const tip = src.clone().add(vec(0.175 * Math.sin(ang), rand() * 0.27, 0.175 * Math.cos(ang)));
        branch(g, m.bronze, src, tip, 0.002);
        for (let n = 0; n < leaves; n++) {
          const base = src.clone().lerp(tip, n / leaves);
          const aa = ang + n * 2.35;
          const v = vec(Math.cos(aa), rand() * 1.7 - 0.41, Math.sin(aa)).normalize();
          foliage.setColorAt(index, colors[Math.floor(rand() * colors.length)]);
          leaf.position.copy(base.addScaledVector(v, 0.06));
          leaf.scale.set(0.026 + rand() * 0.02, 0.083 + rand() * 0.084, 0.05);
          if (sprig) leaf.scale.multiplyScalar(1.46);
          leaf.quaternion.setFromUnitVectors(vec(0, 1, 0), v);
          leaf.rotateY(rand() * pi);
          leaf.updateMatrix();
          foliage.setMatrixAt(index++, leaf.matrix);
        }
      }
    }
  }
}
// Positions in metres. The three products share the same rug plane.
export const placement = {
  delphine: [0, 0.019, 0, 0],
  kinita: [-0.245, 0.019, 0.38, 0],
  biles: [-1.36, 0.019, 2.14, 1.93],
};
export function interior(scene, materials, items, fine) {
  // Seed immediately after drawing the surfaces. Both modes use the same
  // positions for books, plants and ceramics, even on parallel mounts.
  const m = { ...materials, rand: random(3745378538) };
  const architecture = add(scene, new T.Group(), 0, 0, 0);
  architecture.userData.fine = fine;
  const walls = [
    [salon, 0, -3.1, 0],
    [windows, 4.2, 0.7, -pi / 2],
    [hearth, 0, 4.5, pi],
    [library, -4.2, 0.7, pi / 2],
  ].map(([fill, x, z, a]) => {
    const g = add(architecture, new T.Group(), x, 0, z, a);
    fill(g, m);
    batch(g);
    return g;
  });
  const ceiling = block(scene, m.panel, 0, 3.71, 0.7, 8.4, 0.15, 7.6);
  ceiling.castShadow = false;
  const floor = block(scene, m.floor, 0, -0.071, 0.7, 26.8, 0.142, 25.2);
  m.floor.map.repeat.set(3.3, 3.3);
  floor.castShadow = false;
  block(scene, m.rug, 0, 0.009, 0.4, 5.63, 0.018, 4.72);
  const tree = add(architecture, new T.Group(), 2.78, 0, -1.8);
  olive(tree, m);
  batch(tree);
  const treeShadow = shadow(architecture, 2.78, 0.003, -1.8, 0.61, 0.62, 0.65, 38, true);
  const [tx, , tz] = placement.kinita;
  const styling = add(scene, new T.Group(), tx, 0.419, tz);
  styling.userData.fine = fine;
  book(styling, m, -0.253, 0.021, 0, 0.34, 0.042, 0.243, m.ink);
  const topBook = add(styling, new T.Group(), -0.259, 0.042, -0.009, -0.092);
  book(topBook, m, 0, 0.0165, 0, 0.294, 0.033, 0.223, m.panel);
  bowl(styling, m.brass, -0.286, 0.075, 0.012, 0.075, true);
  vase(styling, m.ceramic, 0.258, 0, -0.025, 0.092, 0.157, true);
  const sprig = add(styling, new T.Group(), 0.258, 0.043, -0.025, -0.75);
  sprig.scale.setScalar(0.192);
  olive(sprig, m, true);
  const shelf = add(scene, new T.Group(), 0.938, 0.192, 0.823, 0.036);
  book(shelf, m, 0, 0.016, 0, 0.186, 0.032, 0.217, m.ink);
  book(shelf, m, -0.005, 0.046, -0.008, 0.173, 0.028, 0.206, m.panel);
  batch(shelf);
  shadow(styling, -0.25, 0.002, 0, 0.36, 0.25, 0.35, 22);
  shadow(styling, 0.26, 0.002, -0.02, 0.13, 0.13, 0.46, 24, true);
  batch(styling);
  for (const [id, g] of Object.entries(items)) {
    add(scene, g, ...placement[id]);
    g.traverse((o) => {
      if (!o.isMesh) return;
      o.castShadow = !o.material.transparent;
      o.receiveShadow = true;
    });
  }
  return function cutaway(camera, plan) {
    const p = camera.position;
    architecture.visible = !plan;
    // Cut away the tree, just like the walls, when looking through it at the seating.
    tree.visible = treeShadow.visible = !(p.x > 2.36 && p.z < -0.66 && p.y < 5.4);
    ceiling.visible = !plan && p.y < 3.51 && Math.abs(p.x) < 4.03 && p.z < 4.2 && p.z > -2.86;
    // Keep walls behind the furniture, cut only those between the viewer and the room.
    const facing = [-p.z - 2.45, p.x - 3.45, p.z - 3.73, -p.x - 3.41];
    walls.forEach((g, i) => (g.visible = facing[i] < 0));
  };
}
