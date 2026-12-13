import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";

// Sweep a tailored cross section and bow its panels between the sewn edges.
function upholstery(profile, span, radius, crown) {
  const shape = new T.ExtrudeGeometry(profile, {
    depth: span - 2 * radius, steps: 14, bevelOffset: -radius,
    bevelThickness: radius, bevelSize: radius, bevelSegments: 5, curveSegments: 9,
  });
  shape.translate(0, 0, radius - span / 2);
  const pos = shape.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const z = pos.getZ(i);
    const loft = 1 - (2 * z / span) ** 2;
    const x = pos.getX(i), y = pos.getY(i);
    pos.setXYZ(i, x * (1 + 0.024 * loft), y + crown * loft * Math.max(0, (y - 0.03) / 0.73), z);
  }
  shape.deleteAttribute("normal");
  const smooth = mergeVertices(shape);
  smooth.computeVertexNormals();
  return smooth;
}

export function channel(span) {
  // One continuous run from the waterfall front, over the seat, up and around the back.
  const s = new T.Shape();
  s.moveTo(-0.461, 0.03);
  s.lineTo(0.457, 0.03);
  s.bezierCurveTo(0.49, 0.03, 0.493, 0.052, 0.493, 0.091);
  s.bezierCurveTo(0.493, 0.37, 0.506, 0.411, 0.36, 0.415);
  s.bezierCurveTo(0.28, 0.419, 0.231, 0.409, 0.2, 0.395);
  s.bezierCurveTo(0.146, 0.416, -0.037, 0.418, -0.134, 0.391);
  s.bezierCurveTo(-0.166, 0.417, -0.169, 0.753, -0.332, 0.76);
  s.bezierCurveTo(-0.467, 0.769, -0.493, 0.726, -0.493, 0.64);
  s.lineTo(-0.493, 0.096);
  s.bezierCurveTo(-0.493, 0.053, -0.49, 0.03, -0.461, 0.03);
  return upholstery(s, span, 0.024, 0.019).rotateY(-Math.PI / 2);
}

export function flaredArm() {
  const a = new T.Shape();
  a.moveTo(-0.01, 0.03);
  a.lineTo(0.021, 0.03);
  a.bezierCurveTo(0.173, 0.149, 0.264, 0.398, 0.264, 0.567);
  a.bezierCurveTo(0.264, 0.636, 0.246, 0.64, 0.193, 0.64);
  a.bezierCurveTo(0.042, 0.632, -0.01, 0.478, -0.01, 0.352);
  a.closePath();
  return upholstery(a, 0.99, 0.013, 0.024);
}

export function scatter(k, parent, cloth) {
  const cushion = k.group(parent);
  // Run the gathered seam around the equator. The lower edge compresses
  // against the seat and the faces swell on either side of the stitching.
  const shell = new T.SphereGeometry(1, 80, 28).rotateX(Math.PI / 2);
  const pos = shell.attributes.position;
  function surface(x, y, z) {
    const angle = Math.atan2(y, x);
    const fold = Math.cos(26 * angle + Math.sin(9 * angle)) * Math.exp(-8 * z * z);
    const radius = 0.182 + 0.0016 * fold + 0.0025 * Math.sin(3 * angle) * (1 - z * z);
    const rise = y * (radius + 0.008);
    const base = rise < -0.135 ? -0.135 + (rise + 0.135) * 0.5 : rise;
    return [x * radius, base, z * (0.099 + 0.029 * (1 - z * z) + 0.005 * fold)];
  }
  for (let i = 0; i < pos.count; i++) {
    pos.setXYZ(i, ...surface(pos.getX(i), pos.getY(i), pos.getZ(i)));
  }
  shell.computeVertexNormals();
  k.mesh(cushion, cloth, shell, [0, 0, 0]);
  const welt = Array.from({ length: 80 }, (_, i) => {
    const a = i * Math.PI / 40;
    return new T.Vector3(...surface(Math.cos(a), Math.sin(a), 0));
  });
  const seam = new T.CatmullRomCurve3(welt, true);
  k.mesh(cushion, cloth, new T.TubeGeometry(seam, welt.length, 0.002, 6, true));
  return cushion;
}

// Kidman P20326–29. Loveseat and sofa share the section width, flare and depth.
export function kidman(k, width, colour) {
  const g = k.group();
  const cloth = k.mat("fabric", colour);
  const foot = k.mat("wood", "#30241e");
  const warm = new T.Color(colour).r > 0.5;
  const contrast = k.mat("fabric", warm ? "#ac998c" : "#e2dcd4");
  const sections = width > 2 ? 4 : 3;
  const edge = width / 2 - 0.27;
  const span = 2 * edge / sections;
  const panel = channel(span + 0.002);
  const arm = flaredArm();
  for (let i = 0; i < sections; i++) {
    const x = span * (i + 0.5) - edge;
    k.mesh(g, cloth, panel, [x, 0, 0]);
    k.pipe(g, cloth, [-0.46, -0.25, 0, 0.25, 0.46].map((t) =>
      [x + t * span, 0.653 + 0.016 * (1 - 4 * t * t), -0.493 - 0.011 * (1 - 4 * t * t)]), 0.0016);
  }
  const pillow = scatter(k, g, contrast);
  for (const sign of [-1, 1]) {
    const side = k.group(g);
    side.position.x = sign * edge;
    if (sign < 0) side.rotation.y = Math.PI;
    k.mesh(side, cloth, arm, [0, 0, 0]);
    for (const z of [-0.42, 0.42]) k.cylinder(side, foot, 0.028, 0.026, 0.038, [-0.082, 0.019, z]);
    k.pipe(side, cloth, [-0.476, -0.3, 0, 0.3, 0.476].map((z) =>
      [0.262 + 0.006 * (1 - 4 * z * z), 0.591 + 0.018 * (1 - 4 * z * z), z]), 0.0017);
    const outer = sign < 0 ? pillow : pillow.clone();
    if (sign > 0) g.add(outer);
    outer.position.set(sign * (edge - 0.126), 0.563, -0.068);
    outer.rotation.set(-0.32, -sign * 0.44, -sign * 0.14, "YXZ");
    if (sections === 4) {
      const inner = outer.clone();
      inner.position.set(sign * (edge - 0.419), 0.565, 0.035);
      inner.rotation.set(-0.34, -sign * 0.55, sign * 0.08, "YXZ");
      g.add(inner);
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
  const rim = [[0.35, 0.417], [0.378, 0.417], [0.38, 0.419], [0.38, 0.445],
    [0.379, 0.446], [0.376, 0.446], [0.375, 0.445], [0.375, 0.431],
    [0.35, 0.431], [0.35, 0.417]];
  k.mesh(g, bronze, new T.LatheGeometry(rim.map(([r, y]) => new T.Vector2(r, y)), 112), [0, 0, 0]);
  k.cylinder(g, glass, 0.3755, 0.3755, 0.009, [0, 0.4355, 0], 112);
  const bend = new T.Shape();
  bend.moveTo(0.082, 0.005);
  bend.absarc(0.082, 0.082, 0.077, -Math.PI / 2, -Math.PI, true);
  bend.lineTo(0, 0.082);
  bend.absarc(0.082, 0.082, 0.082, -Math.PI, -Math.PI / 2, false);
  bend.closePath();
  const brace = new T.ExtrudeGeometry(bend, { depth: 0.026, bevelEnabled: false }).rotateX(Math.PI / 2);
  for (let i = 0; i < 4; i++) {
    const leg = k.group(g);
    leg.rotation.y = i * Math.PI / 2;
    k.cylinder(leg, bronze, 0.0105, 0.0105, 0.46, [0.3895, 0.23, 0]);
    k.box(leg, bronze, [0.307, 0.026, 0.01], [0.2355, 0.087, 0], 0.001);
    k.mesh(leg, bronze, brace, [0, 0.1, 0]);
  }
  return g;
}
