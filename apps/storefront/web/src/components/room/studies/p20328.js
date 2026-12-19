import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";
import { finishChair as batch } from "./dining.js";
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
export function channel(span, bendRadius = 0, phase = 0) {
  const s = new T.Shape();
  s.moveTo(-0.461, 0.03);
  s.lineTo(0.457, 0.03);
  s.bezierCurveTo(0.49, 0.03, 0.493, 0.052, 0.493, 0.091);
  s.bezierCurveTo(0.497, 0.36, 0.511, 0.411, 0.36, 0.415);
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
    // The seam allowance rolls under the next panel. The five rows
    // of the bevel carry the raised fold and the shadow in its return.
    const margin = span / 2 - Math.abs(p.z);
    const lip = Math.exp(-(((margin - .012) / .006) ** 2));
    const turn = Math.exp(-((margin / .008) ** 2));
    const tension = 39 * p.x + 31 * p.y + phase + 1.9 * Math.sin(15 * p.x - phase + 5 * t);
    const gather = edge * (0.5 + 0.5 * Math.sin(tension + 7 * t)) ** 4;
    const back = T.MathUtils.smoothstep(p.y, .39, .55);
    const waist = Math.exp(-(((p.y - .54 + .014 * Math.sin(8 * t + phase)) / .092) ** 2));
    const spanRoll = .0032 * lip - .004 * gather;
    p.x += spanRoll * Math.tanh(16 * (p.x + .33)) + .009 * waist * loft;
    p.y += spanRoll * (seat + back) - .007 * valley * loft;
    p.x *= 1 + 0.024 * loft;
    p.y += 0.019 * loft * (p.y - 0.03) / 0.73 - 0.003 * valley;
    let tone = 1 - 0.19 * edge - 0.41 * valley - 0.33 * Math.exp(-p.y * 8)
      - 0.32 * turn - 0.14 * gather + 0.08 * lip;
    if (bendRadius) {
      const angle = -t * Math.PI / 2;
      const seam = Math.min(Math.abs(t), Math.abs(Math.abs(t) - 0.27));
      const tuck = Math.exp(-2200 * seam ** 2) * T.MathUtils.smoothstep(p.y, 0.4, 0.53);
      const r = bendRadius - p.x + 0.022 * tuck * Math.tanh(23 * (p.x + 0.33));
      p.set(r * Math.sin(angle), p.y - 0.024 * tuck, -r * Math.cos(angle));
      tone -= 0.48 * tuck;
    } else {
      p.set(-p.z, p.y, p.x);
    }
    return Math.max(.19, tone);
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
    const gather = t ** 8 * Math.sin(37 * p.y + 4 * t) * Math.sin(28 * p.x + 2 * t);
    p.x += .003 * gather * T.MathUtils.smoothstep(p.y, .1, .35);
    p.x *= 1 + 0.024 * loft;
    p.y += 0.024 * loft * (p.y - 0.03) / 0.73;
    return 0.99 - 0.23 * Math.exp(-p.y * 6) - 0.17 * t ** 8
      - .18 * Math.exp(-((p.x / .075) ** 2)) + .05 * gather;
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
  welt(k, cover, cloth, path, 0.0024);
  return cover;
}

// Soft round scatters. The gathers start at the joined discs, fan out over
// the face and fade before the middle. Compress the bottom against the seat.
export function scatter(k, parent, cloth, phase = 0) {
  function fill(p) {
    const angle = Math.atan2(p.y, p.x);
    const t = p.z, edge = Math.exp(-3.2 * t * t) * (1 - t * t) ** 2;
    // Offset gathered pleats about the seam. The fabric between them
    // stays taut, with the longer darts reaching in over the face.
    const bias = Math.sin(3 * angle + phase);
    const folds = 14 * angle + 1.42 * Math.sin(5 * angle + phase) + (4 + 3 * bias) * t;
    const pull = edge * (0.5 + 0.5 * Math.cos(folds)) ** 4 * (.74 + .26 * bias);
    const swell = (1 - t * t) * (bias + .48 * Math.sin(5 * angle - phase));
    const r = 0.181 + 0.0035 * swell - 0.003 * pull;
    p.x *= r;
    p.y *= r + 0.009;
    if (p.y < -0.116) p.y = -0.116 + (p.y + 0.116) * 0.45;
    p.z = t * (0.094 + 0.026 * (1 - t * t) - 0.063 * pull) + 0.008 * swell;
    return 1 - 0.34 * pull - 0.42 * Math.max(0, -p.y / 0.16) ** 3 - 0.12 * edge;
  }
  const segments = 96;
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

// Soften the contact on the actual curved seat and back. Evaluate it in
// cushion space, so the shadow follows the lean and cannot float off a roll.
export function settle(panels, pillows) {
  const local = new T.Vector3();
  for (const panel of panels) {
    panel.updateMatrix();
    const contacts = pillows.filter(p => Math.abs(p.position.x - panel.position.x) < .53);
    if (!contacts.length) continue;
    // A neighbouring panel can share all the geometry except this tint.
    const { index, attributes } = panel.geometry;
    const { position } = attributes;
    const color = attributes.color.clone();
    panel.geometry = new T.BufferGeometry();
    panel.geometry.index = index;
    panel.geometry.attributes = { ...attributes, color };
    for (const pillow of contacts) {
      pillow.updateMatrix();
      const transform = pillow.matrix.clone().invert().multiply(panel.matrix);
      for (let i = 0; i < position.count; i++) {
        local.fromBufferAttribute(position, i).applyMatrix4(transform);
        const d = (local.x / .19) ** 2 + (local.y / .18) ** 2 + (local.z / .105) ** 2;
        if (d > 2.8) continue;
        const shade = color.getX(i) * (.5 + .5 * T.MathUtils.smoothstep(d, .65, 2.8));
        color.setXYZ(i, shade, shade, shade);
      }
    }
  }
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
  const panels = [channel(span + 0.002), channel(span + 0.002, 0, 2.4)];
  const arm = tailoredArm(k, cloth);
  const seats = [], pillows = [];
  for (let i = 0; i < sections; i++) {
    const x = span * (i + 0.5) - edge;
    seats.push(k.mesh(g, cloth, panels[i % 2], [x, 0, 0]));
  }
  for (const sign of [-1, 1]) {
    const side = k.group(g);
    side.position.x = sign * edge;
    if (sign < 0) side.rotation.y = Math.PI;
    side.add(arm.clone());
    for (const z of [-0.42, 0.42]) k.cylinder(side, foot, 0.028, 0.026, 0.038, [-0.082, 0.019, z]);
    const outer = scatter(k, g, contrast, sign);
    outer.position.set(sign * (edge - 0.106), 0.546, -0.079 + sign * .013);
    pillows.push(outer);
    outer.rotation.set(-0.31 + .04 * sign, -sign * 0.55, -sign * 0.14 + .07, "YXZ");
    if (sections === 4) {
      const inner = scatter(k, g, contrast, sign * 2.5);
      inner.position.set(sign * (edge - 0.405), 0.543, -.009 - sign * .022);
      pillows.push(inner);
      inner.rotation.set(-0.31 - sign * .065, -sign * 0.37, sign * 0.11, "YXZ");
    }
  }
  settle(seats, pillows);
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
  const band = new T.LatheGeometry(rim.map(([r, y]) => new T.Vector2(r, y)), 112);
  const { position, uv } = band.attributes;
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, uv.getX(i) * .76 * Math.PI, position.getY(i));
  }
  k.mesh(g, bronze, band);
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
    k.cylinder(leg, bronze, 0.0105, 0.0105, 0.451, [0.3895, 0.2285, 0], 32);
    k.cylinder(leg, bronze, .0105, .0105, .006, [.3895, .457, 0], 32);
    k.cylinder(leg, liner, 0.009, 0.0085, 0.003, [0.3895, 0.0015, 0], 24);
    k.box(leg, bronze, [0.307, 0.026, 0.01], [0.2355, 0.087, 0], 0.001);
    k.mesh(leg, bronze, brace, [0, 0.0994, 0]);
  }
  return batch(k, g);
}
