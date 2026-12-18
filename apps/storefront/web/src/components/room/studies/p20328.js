import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";
import { fabric, finish, welt } from "./living.js";

// Unroll strips along the upholstery profile. The front and back caps
// are separate cuts, so the weave does not stretch across a rounded end.
function upholstery(profile, span, radius, steps, shape) {
  const blank = new T.ExtrudeGeometry(profile, {
    depth: span - 2 * radius, steps, bevelOffset: -radius,
    bevelThickness: radius, bevelSize: radius, bevelSegments: 5, curveSegments: 11,
  }).translate(0, 0, radius - span / 2);
  const { position, uv, normal } = blank.attributes;
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), y = position.getY(i), z = position.getZ(i);
    const cap = Math.abs(normal.getZ(i)) > 0.8;
    const upright = Math.abs(normal.getX(i)) > Math.abs(normal.getY(i));
    uv.setXY(i, cap ? x : z, cap || upright ? y : x);
  }
  blank.deleteAttribute("normal");
  const cover = mergeVertices(blank);
  return finish(cover, shape);
}

// One section runs continuously from the waterfall front to the back.
// At the corner the whole seat bends, while only the back splits into lobes.
export function channel(span, bendRadius = 0) {
  const s = new T.Shape();
  s.moveTo(-0.461, 0.03);
  s.lineTo(0.457, 0.03);
  s.bezierCurveTo(0.49, 0.03, 0.493, 0.052, 0.493, 0.091);
  s.bezierCurveTo(0.493, 0.37, 0.506, 0.411, 0.36, 0.415);
  s.bezierCurveTo(0.28, 0.419, 0.231, 0.409, 0.2, 0.405);
  s.bezierCurveTo(0.146, 0.416, -0.037, 0.418, -0.134, 0.391);
  s.bezierCurveTo(-0.166, 0.417, -0.169, 0.753, -0.332, 0.76);
  s.bezierCurveTo(-0.467, 0.769, -0.493, 0.726, -0.493, 0.64);
  s.bezierCurveTo(-0.498, 0.47, -0.497, 0.21, -0.493, 0.096);
  s.bezierCurveTo(-0.493, 0.053, -0.49, 0.03, -0.461, 0.03);
  return upholstery(s, span, 0.024, bendRadius ? 72 : 14, p => {
    const t = p.z / span;
    const loft = 1 - 4 * t * t;
    const edge = (2 * t) ** 8;
    const seat = Math.exp(-((p.y - 0.4) ** 2) / 0.003);
    const valley = seat * Math.exp(-((p.x + 0.137) ** 2) / 0.005);
    const gather = Math.sin(61 * p.x + 4 * t) * Math.sin(53 * p.y - 5 * t) * edge;
    p.x *= 1 + 0.024 * loft + 0.003 * gather;
    p.y += 0.019 * loft * (p.y - 0.03) / 0.73 + 0.002 * gather - 0.003 * valley;
    let tone = 1 - 0.24 * edge - 0.32 * valley - 0.29 * Math.exp(-p.y * 8) + 0.04 * gather;
    if (bendRadius) {
      const angle = -t * Math.PI / 2;
      const seam = Math.min(Math.abs(t), Math.abs(Math.abs(t) - 0.27));
      const tuck = Math.exp(-2200 * seam ** 2) * T.MathUtils.smoothstep(p.y, 0.4, 0.53);
      const r = bendRadius - p.x + 0.022 * tuck * Math.tanh(23 * (p.x + 0.33));
      p.set(r * Math.sin(angle), p.y - 0.024 * tuck, -r * Math.cos(angle));
      tone -= 0.38 * tuck;
    } else {
      p.set(-p.z, p.y, p.x);
    }
    return tone;
  });
}

// Sew the outside arm panel along the actual curve of the flare. Continue
// the cord down each end instead of leaving two exposed tips on the crest.
function armPattern() {
  const a = new T.Shape();
  a.moveTo(-0.01, 0.03);
  a.lineTo(0.021, 0.03);
  a.bezierCurveTo(0.173, 0.149, 0.264, 0.398, 0.264, 0.567);
  a.bezierCurveTo(0.264, 0.636, 0.246, 0.64, 0.193, 0.64);
  a.bezierCurveTo(0.042, 0.632, -0.01, 0.478, -0.01, 0.352);
  a.closePath();
  function fill(p) {
    const t = p.z / 0.495, loft = 1 - t * t;
    p.x *= 1 + 0.024 * loft;
    p.y += 0.024 * loft * (p.y - 0.03) / 0.73;
    return 0.99 - 0.23 * Math.exp(-p.y * 6) - 0.14 * t ** 8;
  }
  return { a, fill };
}

export function flaredArm({ a, fill } = armPattern()) {
  return upholstery(a, 0.99, 0.013, 22, fill);
}

export function tailoredArm(k, cloth) {
  const { a, fill } = armPattern();
  const cover = k.mesh(k.group(), cloth, flaredArm({ a, fill }));
  const path = [];
  function point(curve, t, z) {
    const { x, y } = a.curves[curve].getPoint(t);
    const p = new T.Vector3(x, y, z);
    fill(p);
    return p;
  }
  for (let i = 0; i <= 16; i++) path.push(point(1, i / 16, -0.459));
  for (let i = 1; i < 5; i++) path.push(point(2, 0.05 * i, -0.459 + i * i * 0.001));
  for (let i = 0; i <= 22; i++) path.push(point(2, 0.22, 0.432 * (i / 11 - 1)));
  for (let i = 4; i > 0; i--) path.push(point(2, 0.05 * i, 0.459 - i * i * 0.001));
  for (let i = 16; i >= 0; i--) path.push(point(1, i / 16, 0.459));
  welt(k, cover, cloth, path, 0.002);
  return cover;
}

// Soft round scatters. The gathers start at the joined discs, fan out over
// the face and fade before the middle. Compress the bottom against the seat.
export function scatter(k, parent, cloth, phase = 0) {
  function fill(p) {
    const angle = Math.atan2(p.y, p.x);
    const t = p.z, edge = Math.exp(-6 * t * t);
    const folds = 18 * angle + 1.8 * Math.sin(7 * angle + phase) + 5 * t;
    const pull = edge * (0.5 + 0.5 * Math.cos(folds)) ** 3;
    const swell = (1 - t * t) * Math.sin(3 * angle + phase);
    const r = 0.183 + 0.004 * swell - 0.004 * pull;
    p.x *= r;
    p.y *= r + 0.009;
    if (p.y < -0.13) p.y = -0.13 + (p.y + 0.13) * 0.51;
    p.z = t * (0.091 + 0.018 * (1 - t * t) - 0.037 * pull) + 0.004 * swell;
    return 1 - 0.19 * pull - 0.31 * Math.max(0, -p.y / 0.162) ** 3 - 0.1 * edge;
  }
  const segments = 112;
  const shell = new T.SphereGeometry(1, segments, 24).rotateX(Math.PI / 2);
  const cover = k.mesh(parent, cloth, finish(shell, (p, i, uv) => {
    // Approximate the arc length from each face to the welt so the
    // weave follows the rounded edge without stretching at the join.
    const r = Math.hypot(p.x, p.y);
    const angle = Math.atan2(r, Math.abs(p.z));
    const scale = r > 1e-6 ? (0.183 * angle - 0.012 * angle ** 3) / r : 0.183;
    uv.setXY(i, p.x * scale, p.y * scale * 1.05);
    return fill(p);
  }));
  const seam = Array.from({ length: segments }, (_, i) => {
    const a = 2 * i * Math.PI / segments;
    const p = new T.Vector3(Math.cos(a), Math.sin(a), 0);
    fill(p);
    return p;
  });
  welt(k, cover, cloth, seam, 0.002, true);
  return cover;
}

// Kidman P20326–29. Loveseat and sofa share the section width, flare and depth.
export function kidman(k, width, colour) {
  const g = k.group();
  const cloth = fabric(k, colour);
  const foot = k.mat("wood", "#30241e");
  const warm = new T.Color(colour).r > 0.5;
  const contrast = fabric(k, warm ? "#ac998c" : "#e2dcd4");
  const sections = width > 2 ? 4 : 3;
  const edge = width / 2 - 0.27;
  const span = 2 * edge / sections;
  const panel = channel(span + 0.002);
  const arm = tailoredArm(k, cloth);
  for (let i = 0; i < sections; i++) {
    const x = span * (i + 0.5) - edge;
    k.mesh(g, cloth, panel, [x, 0, 0]);
  }
  for (const sign of [-1, 1]) {
    const side = k.group(g);
    side.position.x = sign * edge;
    if (sign < 0) side.rotation.y = Math.PI;
    side.add(arm.clone());
    for (const z of [-0.42, 0.42]) k.cylinder(side, foot, 0.028, 0.026, 0.038, [-0.082, 0.019, z]);
    const outer = scatter(k, g, contrast, sign);
    outer.position.set(sign * (edge - 0.106), 0.55, -0.09);
    outer.rotation.set(-0.28, -sign * 0.53, -sign * 0.14, "YXZ");
    if (sections === 4) {
      const inner = scatter(k, g, contrast, sign * 2.5);
      inner.position.set(sign * (edge - 0.405), 0.546, -0.021);
      inner.rotation.set(-0.34, -sign * 0.43, sign * 0.08, "YXZ");
    }
  }
  return g;
}

export function main(k) {
  return kidman(k, 2.32, "#ddcfc4");
}

// Sophia P61551PC2. Four posts and a pierced stretcher as in the two lead photos.
export function accent(k) {
  const g = k.group();
  const bronze = k.mat("metal", "#907b6e");
  const glass = k.mat("glass", "#534e53").clone();
  glass.opacity = 0.48;
  const rim = [[0.35, 0.417], [0.378, 0.417], [0.3796, 0.4174], [0.38, 0.419], [0.38, 0.445],
    [0.379, 0.446], [0.376, 0.446], [0.375, 0.445], [0.375, 0.431],
    [0.35, 0.431], [0.35, 0.417]];
  k.mesh(g, bronze, new T.LatheGeometry(rim.map(([r, y]) => new T.Vector2(r, y)), 112), [0, 0, 0]);
  // The smoked plate sits inside the raised lip on a recessed seat.
  const liner = k.mat("matte", "#403630");
  const gasket = [[0.374, 0.431], [0.374, 0.432], [0.351, 0.432], [0.351, 0.431]];
  k.mesh(g, liner, new T.LatheGeometry(gasket.map(([r, y]) => new T.Vector2(r, y)), 112));
  k.cylinder(g, glass, 0.3745, 0.3745, 0.008, [0, 0.436, 0], 112);
  const bend = new T.Shape();
  bend.moveTo(0.082, 0.005);
  bend.absarc(0.082, 0.082, 0.077, -Math.PI / 2, -Math.PI, true);
  bend.lineTo(0, 0.082);
  bend.absarc(0.082, 0.082, 0.082, -Math.PI, -Math.PI / 2, false);
  bend.closePath();
  const brace = new T.ExtrudeGeometry(bend, {
    depth: 0.0248, bevelThickness: 0.0006, bevelSize: 0.0006, bevelSegments: 2,
  }).rotateX(Math.PI / 2);
  for (let i = 0; i < 4; i++) {
    const leg = k.group(g);
    leg.rotation.y = i * Math.PI / 2;
    k.cylinder(leg, bronze, 0.0105, 0.0105, 0.457, [0.3895, 0.2315, 0], 32);
    k.cylinder(leg, liner, 0.009, 0.0085, 0.003, [0.3895, 0.0015, 0], 24);
    k.box(leg, bronze, [0.307, 0.026, 0.01], [0.2355, 0.087, 0], 0.001);
    k.mesh(leg, bronze, brace, [0, 0.0994, 0]);
  }
  return g;
}
