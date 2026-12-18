import * as T from "three";
import { smoothNormals } from "./kit.js";

const { sin, cos, abs, exp, PI } = Math;
const quarterTurn = PI / 2;

export function cloth(k, kind, color) {
  const material = k.mat(kind, color).clone();
  material.vertexColors = true;
  return material;
}

// Tint the fabric where light cannot reach the compressed seams. Each pattern
// owns its UVs so the texture follows the cloth through the folds.
export function tailor(geometry, cut, continuous = true) {
  const { position, uv } = geometry.attributes;
  const nap = new T.BufferAttribute(new Float32Array(position.count * 3), 3);
  const point = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    point.fromBufferAttribute(position, i);
    const tone = cut(point, uv, i);
    nap.setXYZ(i, tone, tone, tone);
    position.setXYZ(i, point.x, point.y, point.z);
  }
  geometry.setAttribute("color", nap);
  if (continuous) return smoothNormals(geometry);
  geometry.computeVertexNormals();
  return geometry;
}

// One velvet panel. The fabric turns into the joint rapidly at the perimeter,
// with just a little fullness across the middle of the pad.
export function pad(width, height, depth) {
  return tailor(new T.PlaneGeometry(2, 2, 18, 14), (p, uv, i) => {
    const u = sin(p.x * quarterTurn), v = sin(p.y * quarterTurn);
    const crown = ((1 - u ** 10) * (1 - v ** 10)) ** .37;
    const corner = (u * v) ** 10;
    p.x = u * (width / 2 - .004 * corner);
    p.y = v * (height / 2 - .004 * corner);
    p.z = depth * (.86 * crown + .14 * (1 - u * u) * (1 - v * v));
    uv.setXY(i, p.x, p.y);
    return .43 + .56 * crown + .023 * sin(7 * u + 2 * cos(4 * v));
  });
}

// Each sham has its own bias and gathers. Let the bottom flatten onto the
// sheet and pull the top seam lower in the centre between the two ears.
export function sham(k, bed, material, cord, [w, h, depth], [x, base, z], { tuck = .03, pile = false, lean = .21 } = {}) {
  const seed = x * 17 + z * 23;
  const across = w > .6 ? 40 : 32, down = pile ? 38 : 28;
  const gather = t => .27 * t + .73 * sin(t * quarterTurn);
  function shape(p) {
    const { x: u, y: v, z: face } = p;
    const end = abs(u), edge = abs(v);
    const a = 1 - u * u, b = 1 - v * v;
    const fill = ((1 - u ** 4) * (1 - v ** 4)) ** .53;
    const warp = 3 * sin(6 * u + seed) + 2 * cos(4 * v - seed);
    const fold = (1 - (u * v) ** 4) * (
      exp(-7 * (1 - end)) * sin(17 * v + 8 * u + .6 * warp)
      + exp(-9 * (1 - edge)) * sin(23 * u - 7 * v + .6 * warp)
    );
    const ridge = pile ? sin(13 * v + 1.6 * cos(4 * u + 2 * v + seed)
      + .8 * sin(9 * u + 5 * v + seed) + .4 * cos(6 * u - 8 * v)) : 0;
    const loft = depth * (.85 + .15 * a * b) + .016 * fold + .007 * ridge;
    p.x = u * w * (.5 - .038 * b + .0013 * fold);
    p.y = h * v * .5 - Math.max(0, v) ** 3 * (tuck * (1 - end) + .008 * a * sin(5 * u + seed))
      + b * (.007 * sin(4 * u + seed) + .002 * fold);
    // Ease both sides of each corner into a radius wider than the cord.
    // The same square-to-circle mapping rounds the shell and the piping.
    const r = tuck > .04 ? .026 : .016;
    const dx = Math.max(0, 1 - (1 - end) * w / (2 * r));
    const dy = Math.max(0, 1 - (1 - edge) * h / (2 * r));
    p.x -= Math.sign(u) * r * dx * (1 - Math.sqrt(1 - dy * dy * .4));
    p.y -= Math.sign(v) * r * dy * (1 - Math.sqrt(1 - dx * dx * .4));
    const twist = .007 * cos(6 * v + seed) * u + .009 * sin(5 * u + seed) * v;
    p.z = face * (.0025 + fill * loft) + twist;
    return .78 + .22 * fill + .09 * fold - .32 * Math.max(0, -v) ** 4 + .05 * ridge;
  }
  const geo = tailor(new T.BoxGeometry(2, 2, 2, across, down, 1), (p, uv, i) => {
    p.x = gather(p.x);
    p.y = gather(p.y);
    uv.setXY(i, .5 + .76 * x + p.x * w / 2, .5 + p.y * h / 2);
    return shape(p);
  }, false); // Keep the pinched edge crisp under the cord.
  const pillow = k.mesh(bed, material, geo, [x, base + h / 2 - .019, z]);
  pillow.rotation.set(-lean, .04 * sin(seed), .018 * cos(seed), "YXZ");

  // Follow the same cut edge. Keep every sample at the tightly rounded
  // corners and skip alternate points along the straighter runs.
  const seam = [];
  function edge(count, point) {
    for (let j = 0; j < count; j++) {
      if (j > 4 && j < count - 4 && j % 2) continue;
      const p = point(gather(1 - 2 * j / count));
      shape(p);
      seam.push(p.toArray());
    }
  }
  for (const sign of [-1, 1]) {
    edge(across, t => new T.Vector3(sign * t, sign, 0));
    edge(down, t => new T.Vector3(-sign, sign * t, 0));
  }
  k.pipe(pillow, cord, seam, tuck > .04 ? .0048 : .0027, true);
}

// A fitted cotton sheet and a folded throw. Lay both on the same mattress
// profile, including the small tension folds just inside each shoulder.
export function bedding(k, bed, { top, bottom, foot, radius, throwFabric, from, to, rail = 0 }) {
  const half = .919;
  const head = -.962;
  const flat = half - radius;
  const centre = (head + foot) / 2;
  const depth = (foot - head) / 2;
  const height = (top - bottom) / 2;
  const cotton = cloth(k, "linen", "#fcf8f2");
  function wrinkles(x, z) {
    const edge = exp(-8 * abs(flat - abs(x)));
    const bias = sin(11 * x + 7 * z) + sin(9 * z - 6 * x);
    return .0035 * bias + .0013 * sin(24 * x - 17 * z + 2 * bias)
      + edge * .004 * sin(48 * z + 18 * x + 3 * bias);
  }
  const core = new T.Vector3(flat, height - radius, depth - radius);
  const min = core.clone().negate();
  const normal = new T.Vector3();
  const mattress = new T.BoxGeometry(2, 2, 2, 50, 10, 58);
  const sheet = tailor(mattress, (p, uv, i) => {
    const { x: u, y: v, z: t } = p;
    p.set(half * sin(u * quarterTurn), v * height, depth * sin(t * quarterTurn));
    normal.copy(p);
    p.clamp(min, core);
    normal.sub(p).setLength(radius);
    p.add(normal);
    p.z += centre;
    const { x, y, z } = p;
    const lift = Math.max(0, y / height);
    const rumple = wrinkles(x, z);
    p.y += height + bottom + lift * rumple;
    p.x += rumple * normal.x / radius;
    p.z += normal.z * .036 * sin(35 * x + 8 * y);
    // Project side grain along the fall of the sheet instead of stretching
    // a line of fibres over the vertical faces.
    if (mattress.attributes.normal.getX(i)) uv.setXY(i, z, y);
    else if (mattress.attributes.normal.getZ(i)) uv.setXY(i, x, y);
    else uv.setXY(i, x, z);
    const under = exp(-((Math.max(0, abs(x) - .51) / .16) ** 2) - ((z + .54) / .23) ** 2);
    const hem = Math.max(0, from - z, z - to);
    return 1 - .52 * under - .38 * exp(-hem * 32) - .26 * Math.max(0, -y / height);
  });
  k.mesh(bed, cotton, sheet);

  // Bend the two faces and the stitched returns together. Ease the hanging
  // ends out over the rail, letting each vertical pleat deepen below it.
  const length = flat + quarterTurn * radius + .21;
  const blanket = new T.BoxGeometry(2, 2, 2, 100, 4, 42);
  const cover = tailor(blanket, (p, uv, i) => {
    const { x: u, y: face, z: v } = p;
    const s = abs(u) * length;
    const turn = Math.max(0, s - flat);
    const angle = Math.min(quarterTurn, turn / radius);
    const fall = turn - radius * angle;
    const hem = 1 - abs(v);
    const fold = sin(8 * v + 3 * u + 1.7 * cos(4 * v - 5 * u));
    const wave = .009 * sin(7 * u + 2 * v) + .004 * sin(18 * u - 5 * v);
    const along = (to - from) * (v + 1) / 2;
    const z = from + along + wave + .018 * u;
    const x = Math.sign(u) * (Math.min(flat, s) + radius * sin(angle));
    const tension = sin(14 * v + 2 * cos(13 * u) + 4 * u);
    const ridge = .006 * fold + .003 * tension + .003 * sin(27 * u + 5 * v + fold);
    const loft = .026 + ridge + .006 * exp(-14 * hem);
    const thickness = (sin(quarterTurn * face) + 1) * loft / 2 - .001;
    const lip = cos(quarterTurn * face) * loft / 2;
    // The full-width throw also turns over the foot. At the two corners
    // ease some of that length back into the side drop.
    const wrap = Math.max(0, z - foot + radius) * (1 - .62 * sin(angle) ** 2);
    const front = Math.min(quarterTurn, wrap / radius);
    const drop = wrap - front * radius;
    const overRail = rail * T.MathUtils.smoothstep(fall, 0, .13);
    const drape = overRail + fall * (.094 + .044 * fold + .029 * tension);

    p.x = x + Math.sign(u) * (thickness * sin(angle) + drape);
    p.y = top - radius + (radius + thickness) * cos(angle) * cos(front)
      - fall - drop + wrinkles(x, z) + fall * wave * 4 - lip * Math.max(abs(u), sin(front));
    p.z = Math.min(z, foot - radius) + (radius + thickness * cos(angle)) * sin(front) + lip * v * cos(front);
    if (blanket.attributes.normal.getZ(i)) uv.setXY(i, u * length, -.016 * (face - 1));
    else if (blanket.attributes.normal.getX(i)) uv.setXY(i, .016 * face, along);
    else uv.setXY(i, u * length, along);
    return .78 + .21 * face + .06 * fold + .038 * tension - .18 * exp(-24 * hem);
  });
  k.mesh(bed, throwFabric, cover);
}
