import * as T from "three";
import { finishChair as batch, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";
import { cushion, fabric, padded, perimeter, welt } from "./living.js";

const { PI, sin, cos } = Math;

// P20301PC3 Scarlett. The 1 m seat depth excludes the estimated chaise extension.
export function main(k) {
  const sofa = k.group();
  const ivory = fabric(k, "#eee6d9");
  const walnut = k.mat("wood", "#37271f");
  const angle = 0.49;
  function section(x, w, depth, panels, left = false) {
    const part = k.group();
    // Keep the outside arm square to its seat. The opposite edge mitres into
    // the centre module along the full depth, including the low upholstered rail.
    function shape(p) {
      if (!left) return;
      const offset = (p.x / w + 0.5) * p.z;
      p.x -= sin(angle) * offset;
      p.z += (cos(angle) - 1) * offset;
    }
    function slab(h, y, d, z, r, crown) {
      function fill(p) {
        const u = 2 * p.x / w, v = 2 * p.y / h, t = 2 * p.z / d;
        const seat = crown > 0.01;
        const fold = sin(17 * u + 2 * t + x) * cos(11 * t + 3 * u);
        const load = seat ? Math.exp(-((p.z + z + 0.65) ** 2) / 0.027) : 0;
        const seam = Math.exp(-(((p.y - h / 2 + r) / .019) ** 2)) * (t ** 8 + u ** 8);
        const tension = seat ? .5 * (1 + fold) * (t ** 8 + u ** 8) : 0;
        const rise = (1 - t * t) * (1 - u * u);
        p.y += Math.max(0, v) * rise * (crown + 0.003 * fold - 0.012 * load);
        p.z += z + 0.006 * t * (1 - v * v) * (1 - u * u) * (seat ? 1 : 0);
        p.y -= .004 * tension * v;
        shape(p);
        return 1 - 0.36 * load - 0.31 * Math.max(0, -v) ** 4 - 0.14 * u ** 8
          - .095 * tension - (seat ? .12 * seam : 0);
      }
      const grid = d < 0.2 ? [20, 10, 4] : [24, 4, d > 1 ? 24 : 14];
      const slab = k.mesh(part, ivory, padded([w, h, d], r, grid, fill), [0, y, 0]);
      if (crown < 0.01) return;
      const trim = perimeter(w, d, r, (sx, sz) => {
        const p = new T.Vector3(sx, h / 2 - r, sz);
        fill(p);
        return p;
      });
      welt(k, slab, ivory, trim, 0.0018, true);
    }
    slab(0.165, 0.118, depth, depth / 2 - 1, 0.025, 0);
    slab(0.191, 0.294, depth - 0.16, depth / 2 - 0.92, 0.041, 0.019);
    slab(0.465, 0.426, 0.171, -0.914, 0.034, 0.004);
    for (const side of [-1, 1]) {
      for (const z of [-0.91, depth - 1.075]) {
        const foot = new T.Vector3(side * (w / 2 - 0.065), 0.019, z);
        shape(foot);
        k.box(part, walnut, [0.09, 0.038, 0.092], foot.toArray(), 0.004);
      }
    }
    if (panels) {
      const armWidth = left ? 0.209 : 0.175;
      const armX = (left ? -1 : 1) * (w / 2 + armWidth / 2 - 0.002);
      const run = (depth - (left ? 0 : 0.145)) / panels;
      function sleeveFill(p) {
        const u = 2 * p.x / armWidth, v = p.y / 0.24, t = 2 * p.z / run;
        p.x += 0.013 * u * (1 - v * v) * (1 - t * t);
        p.y += 0.008 * v * (1 - u * u) * (1 - t * t);
        return 0.99 - 0.31 * t ** 8 - 0.24 * Math.max(0, -v) ** 3;
      }
      const sleeve = padded([armWidth, 0.48, run + 0.002], 0.038, [6, 12, 10], sleeveFill);
      const join = perimeter(armWidth, .48, .038, (x, y) => {
        const p = new T.Vector3(x, y, run / 2 - .037);
        sleeveFill(p);
        return p;
      });
      for (let i = 0; i < panels; i++) {
        const z = -1 + (i + 0.5) * run;
        const cover = k.mesh(part, ivory, sleeve, [armX, 0.361, z]);
        welt(k, cover, ivory, join, .00165, true);
      }
      // A recessed return carries the lower arm to the foot of the chaise.
      const railX = (left ? -1 : 1) * (w / 2 + 0.028);
      k.box(part, walnut, [0.064, 0.093, panels * run - 0.07],
        [railX, 0.081, panels * run / 2 - 1], 0.005);
    }
    sofa.add(batch(k, part));
    const yaw = left ? angle : 0;
    part.position.set(x + (1 - cos(yaw)) * w / 2, 0, 0.115 + sin(yaw) * w / 2);
    part.rotation.y = yaw;
    return part;
  }
  function back(part, width, x, z, yaw = 0) {
    const radius = 0.038;
    function fill(p) {
      const u = 2 * p.x / width, v = p.y / 0.2455, t = p.z / 0.082;
      const face = (1 - u * u) * (1 - v * v);
      // Concentrate the two rows either side of the drawn-in seam.
      const faceWeight = Math.max(0, t);
      p.y *= 1 - .72 * Math.exp(-((p.y / .039) ** 2)) * faceWeight;
      const pull = Math.exp(-((p.y / 0.014) ** 2));
      const folds = (0.5 + 0.5 * cos(31 * u + x * 14 + 6 * v + 1.8 * cos(7 * u))) ** 4
        * (v ** 8 + Math.exp(-((p.y / .062) ** 2)));
      p.z += 0.024 * t * face - faceWeight * ((0.011 + face * 0.013) * pull + 0.006 * folds);
      p.y += 0.008 * v * (1 - u * u) * (1 - t * t);
      return 1 - 0.44 * pull * faceWeight - 0.17 * folds - 0.16 * u ** 8 - 0.37 * Math.max(0, -v) ** 4;
    }
    const geo = padded([width, 0.491, 0.164], radius, [26, 22, 4], fill);
    const rest = k.mesh(part, ivory, geo, [x, 0.628, z]);
    rest.rotation.set(-0.219, yaw, 0, "YXZ");
    const path = Array.from({ length: 27 }, (_, i) => {
      const p = new T.Vector3((width / 2 - radius) * (i / 13 - 1), 0, 0.082);
      fill(p);
      return p;
    });
    topstitch(k, rest, k.mat("linen", "#b4a694"), path.map(p => p.toArray()), 0.00105).castShadow = false;
    const rim = perimeter(width, 0.491, radius, (x, y) => {
      const p = new T.Vector3(x, y, 0.044);
      fill(p);
      return p;
    });
    welt(k, rest, ivory, rim, 0.0017, true);
  }
  const wing = section(-1.12, 1.26, 1, 3, true);
  const centre = section(0.29, 1.56, 1, 0);
  const chaise = section(1.57, 1, 1.77, 4);
  back(wing, 1.05, 0.245, -0.702, -0.068);
  back(centre, 0.727, -0.392, -0.747);
  back(centre, 0.71, 0.365, -0.744);
  back(chaise, 0.8, -0.033, -0.746);
  const scatter = [0.396, 0.396, 0.141];
  cushion(k, wing, ivory, scatter, [-0.463, 0.562, -0.473], [-0.32, 0.84, 0.105]);
  cushion(k, chaise, ivory, scatter, [0.33, 0.562, -0.495], [-0.32, -0.74, -0.085]);
  cushion(k, chaise, fabric(k, "#858359"), scatter, [0.352, 0.562, -0.22], [-0.32, -0.93, -0.127]);
  return sofa;
}

// P62726PC6 Stella. Flat radial uprights fold into a single scalloped base.
export function accent(k) {
  const pair = k.group();
  const brass = k.mat("brass", "#e5ba74").clone();
  brass.roughness = 0.38;
  brass.metalness = 0.6;
  const marble = k.mat("marble", "#f0dbc1");
  const step = 2 * PI / 3;
  function plate(g, material, shape, h, y, bevel, cut = 0) {
    const geo = new T.ExtrudeGeometry(shape, {
      depth: h - 2 * bevel, bevelThickness: bevel, bevelSize: bevel, bevelSegments: 3, curveSegments: 36,
    });
    geo.rotateX(-PI / 2);
    if (material === marble) {
      // Preserve the veins through the exposed edges. Offset the cuts so
      // the three sectors do not repeat exactly around the brass spokes.
      const { position, uv } = geo.attributes;
      for (let i = 0; i < position.count; i++) {
        const x = position.getX(i), z = position.getZ(i), drop = h - bevel - position.getY(i);
        uv.setXY(i, x + cut * 0.42 + drop * 0.78, z + cut * 0.23 + drop * 0.6);
      }
    }
    return k.mesh(g, material, smoothNormals(geo), [0, y + bevel, 0]);
  }
  function table(r, h, x, yaw, split) {
    const g = k.group(pair);
    g.position.x = x;
    g.rotation.y = yaw;
    const base = new T.Shape();
    const stone = new T.Shape();
    const rim = r - 0.0018;
    const inset = 0.0077;
    const gap = split ? Math.asin(inset / rim) : 0;
    if (split) {
      // Start with a radial edge. An arc alone would close across its chord.
      stone.moveTo(inset / Math.sqrt(3), inset);
      stone.lineTo(rim * cos(gap), rim * sin(gap));
    }
    stone.absarc(0, 0, rim, gap, split ? step - gap : 2 * PI, false);
    stone.closePath();
    const point = (a, s, t) => [cos(a) * s - sin(a) * t, sin(a) * s + cos(a) * t];
    base.moveTo(r - 0.001, -0.005);
    for (let i = 0; i < 3; i++) {
      const a = i * step;
      base.lineTo(...point(a, r - 0.001, 0.005));
      base.lineTo(...point(a, r - 0.055, 0.005));
      base.bezierCurveTo(...point(a, r * 0.12, 0.005), ...point(a + step, r * 0.12, -0.005),
        ...point(a + step, r - 0.055, -0.005));
      base.lineTo(...point(a + step, r - 0.001, -0.005));
      const leg = k.group(g);
      leg.rotation.y = a;
      k.box(leg, brass, [0.055, h - 0.02, 0.012], [r - 0.0275, h / 2 - 0.007, 0], 0.002);
      const length = split ? r : 0.055;
      if (split) {
        k.box(leg, brass, [length, 0.019, 0.012], [r - length / 2, h - 0.0095, 0], 0.0015);
        // The stone bears on a narrow return under the radial divider.
        k.box(leg, brass, [length - .01, .003, .024], [r - length / 2, h - .0185, 0], .0007);
      } else {
        // The small plate is a continuous disc, carried from below.
        k.box(leg, brass, [.055, .004, .028], [r - .028, h - .018, 0], .001);
      }
      if (split || !i) plate(leg, marble, stone, 0.016, h - (split ? .017 : .016), 0.0018, split ? i : 3);
    }
    plate(g, brass, base, 0.006, 0, 0.001);
  }
  table(0.45, 0.36, -0.236, -0.367, true);
  table(0.25, 0.42, 0.436, -0.162, false);
  return batch(k, pair);
}
