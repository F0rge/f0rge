import * as T from "three";

const { PI, sin, cos } = Math;

// The wings of the seat and the middle pinch in the backrests need a regular
// surface grid. Concentrating samples towards the corners keeps the rolls smooth.
function padding(k, group, fabric, size, centre, radius, sculpt) {
  const geo = new T.BoxGeometry(2, 2, 2, 24, size[2] > 0.2 ? 12 : 24, size[2] > 0.2 ? 24 : 12);
  const position = geo.attributes.position;
  const core = new T.Vector3(...size).multiplyScalar(0.5).subScalar(radius);
  const lower = core.clone().negate();
  const p = new T.Vector3();
  const near = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(position, i);
    for (let j = 0; j < 3; j++) p.setComponent(j, size[j] * 0.5 * sin(p.getComponent(j) * PI / 2));
    near.copy(p).clamp(lower, core);
    p.sub(near).setLength(radius).add(near);
    sculpt(p);
    position.setXYZ(i, p.x, p.y, p.z);
  }
  geo.computeVertexNormals();
  return k.mesh(group, fabric, geo, centre);
}

// P20301PC3 Scarlett. The 1 m seat depth excludes the estimated chaise extension.
export function main(k) {
  const sofa = k.group();
  const ivory = k.mat("fabric", "#eee6d9");
  const thread = k.mat("fabric", "#d9cdbd");
  const walnut = k.mat("wood", "#37271f");
  const angle = 0.49;
  function section(x, w, depth, panels, left = false) {
    const part = k.group(sofa);
    const yaw = left ? angle : 0;
    part.position.set(x + (1 - cos(yaw)) * w / 2, 0, 0.115 + sin(yaw) * w / 2);
    part.rotation.y = yaw;
    // Keep the outside arm square to its seat. The opposite edge mitres into
    // the centre module along the full depth, including the low upholstered rail.
    function shape(p) {
      if (!left) return;
      const offset = (p.x / w + 0.5) * p.z;
      p.x -= sin(angle) * offset;
      p.z += (cos(angle) - 1) * offset;
    }
    function slab(h, y, d, z, r, crown) {
      padding(k, part, ivory, [w, h, d], [0, y, 0], r, (p) => {
        if (p.y > 0) p.y += crown * cos(PI * p.x / w) * cos(PI * p.z / d);
        p.z += z;
        shape(p);
      });
    }
    slab(0.165, 0.118, depth, depth / 2 - 1, 0.025, 0);
    slab(0.191, 0.294, depth - 0.16, depth / 2 - 0.92, 0.041, 0.019);
    slab(0.465, 0.426, 0.171, -0.914, 0.034, 0.004);
    for (const side of [-1, 1]) {
      for (const z of [-0.91, depth - 1.075]) {
        const foot = new T.Vector3(side * (w / 2 - 0.058), 0.019, z);
        shape(foot);
        k.box(part, walnut, [0.09, 0.038, 0.092], foot.toArray(), 0.004);
      }
    }
    if (panels) {
      const armWidth = left ? 0.215 : 0.182;
      const armX = (left ? -1 : 1) * (w / 2 + armWidth / 2 - 0.002);
      const run = (depth - (left ? 0 : 0.145)) / panels;
      for (let i = 0; i < panels; i++) {
        const z = -1 + (i + 0.5) * run;
        k.pillow(part, ivory, [armWidth, 0.48, run + 0.002], [armX, 0.361, z], 0.038);
      }
      if (left) k.box(part, walnut, [0.042, 0.128, 0.96], [-w / 2 - 0.018, 0.064, -0.5], 0.004);
    }
    return part;
  }
  function back(part, width, x, z, yaw = 0) {
    const rest = k.group(part);
    rest.position.set(x, 0.64, z);
    rest.rotation.set(-0.219, yaw, 0, "YXZ");
    padding(k, rest, ivory, [width, 0.491, 0.164], [0, 0, 0], 0.038, (p) => {
      const puff = cos(PI * p.x / width) * cos(PI * p.y / 0.491);
      const tuck = Math.exp(-((p.y / 0.025) ** 2));
      if (p.z > 0) p.z += puff * 0.021 - (0.012 + puff * 0.015) * tuck;
    });
    const seam = Array.from({ length: 15 }, (_, i) => {
      const u = (i - 7) * 0.064;
      return [u * width, 0, 0.071 + 0.006 * cos(PI * u)];
    });
    k.pipe(rest, thread, seam, 0.0017).castShadow = false;
  }
  function scatter(part, fabric, x, z, yaw, tilt) {
    const pillow = k.group(part);
    pillow.position.set(x, 0.569, z);
    pillow.rotation.set(-0.32, yaw, tilt, "YXZ");
    padding(k, pillow, fabric, [0.396, 0.396, 0.146], [0, 0, 0], 0.016, (p) => {
      const u = p.x / 0.198, v = p.y / 0.198;
      const fullness = (1 - u * u) * (1 - v * v);
      p.z *= 0.12 + 1.07 * Math.sqrt(Math.max(0, fullness));
      p.x *= 0.916 + 0.084 * v * v;
      p.y *= 0.925 + 0.075 * u * u;
    });
  }
  const wing = section(-1.12, 1.26, 1, 3, true);
  const centre = section(0.29, 1.56, 1, 0);
  const chaise = section(1.57, 1, 1.77, 4);
  back(wing, 1.05, 0.245, -0.68, -0.068);
  back(centre, 0.727, -0.392, -0.747);
  back(centre, 0.71, 0.365, -0.744);
  back(chaise, 0.8, -0.033, -0.746);
  scatter(wing, ivory, -0.447, -0.473, 0.84, 0.105);
  scatter(chaise, ivory, 0.33, -0.495, -0.74, -0.085);
  scatter(chaise, k.mat("fabric", "#858359"), 0.352, -0.22, -0.93, -0.127);
  return sofa;
}

// P62726PC6 Stella. Flat radial uprights fold into a single scalloped base.
export function accent(k) {
  const pair = k.group();
  const brass = k.mat("brass", "#e5ba74");
  brass.roughness = 0.38;
  brass.metalness = 0.6;
  const marble = k.mat("marble", "#f0dbc1");
  const step = 2 * PI / 3;
  function plate(g, material, shape, h, y, bevel) {
    const geo = new T.ExtrudeGeometry(shape, {
      depth: h - 2 * bevel, bevelThickness: bevel, bevelSize: bevel, bevelSegments: 3, curveSegments: 36,
    });
    return k.mesh(g, material, geo.rotateX(-PI / 2), [0, y + bevel, 0]);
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
      k.box(leg, brass, [length, 0.019, 0.012], [r - length / 2, h - 0.0095, 0], 0.001);
      if (split || !i) plate(leg, marble, stone, 0.016, h - 0.017, 0.0018);
    }
    plate(g, brass, base, 0.006, 0, 0.001);
  }
  table(0.45, 0.36, -0.236, -0.367, true);
  table(0.25, 0.42, 0.436, -0.162, false);
  return pair;
}
