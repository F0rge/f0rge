import * as T from "three";
import { smoothNormals } from "./kit.js";

const { sin, cos, abs, exp, PI } = Math;
const quarterTurn = PI / 2;
const bell = t => exp(-t * t);

// Cloth pulled in at a seam puckers to either side. Use a broad shoulder
// around a narrow crease, with the fabric relaxing away from the join.
const pinch = t => .55 * bell(t * .44) - bell(t) * 1.55;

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
    const crown = ((1 - u ** 8) * (1 - v ** 8)) ** .42;
    const corner = (u * v) ** 10;
    p.x = u * (width / 2 - .004 * corner);
    p.y = v * (height / 2 - .004 * corner);
    const inset = Math.min((1 - abs(u)) * width, (1 - abs(v)) * height) / 2;
    const gather = bell(inset / .036) * (
      pinch((u - .61 * v) * 11) + pinch((v + .69 * u) * 9)
    );
    p.z = depth * crown * (.76 + .24 * (1 - u * u) * (1 - v * v) + .061 * gather);
    uv.setXY(i, p.x, p.y);
    return .26 + .74 * crown ** 1.5 + .13 * gather * crown + .036 * sin(7 * u + 2 * cos(4 * v));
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
    const fill = ((1 - u ** 4) * (1 - v ** 4)) ** .59;
    const warp = 3 * sin(6 * u + seed) + 2 * cos(4 * v - seed);
    const fold = (1 - (u * v) ** 4) * (
      exp(-7 * (1 - end)) * sin(17 * v + 8 * u + .6 * warp)
      + exp(-9 * (1 - edge)) * sin(23 * u - 7 * v + .6 * warp)
    );
    // A few unequal gathers fan out from the side seam. The upper dart
    // starts at the dip in the top, the lower one where the pillow rests.
    const side = Math.sign(u);
    const reach = 1 - end;
    const draw = bell(reach / .36) * (
      pinch(10 * (v - .32 + .16 * sin(seed + side) + .45 * reach))
      + .8 * pinch(11 * (v + .42 - .13 * cos(seed - side) - .56 * reach))
    );
    const dart = bell((1 - v) / .46) * pinch(11 * u + 1.8 * (1 - v) + sin(seed))
      + bell((1 + v) / .32) * pinch(14 * (end - .56) + 4 * (1 + v) + cos(seed));
    const crease = .74 * draw + dart;
    const ridge = pile ? sin(13 * v + 1.6 * cos(4 * u + 2 * v + seed)
      + .8 * sin(9 * u + 5 * v + seed) + .4 * cos(6 * u - 8 * v)) : 0;
    const loft = depth * (.9 + .1 * a * b) + .014 * fold + .023 * crease + .011 * ridge;
    p.x = u * w * (.5 - .031 * b + .003 * fold + .006 * draw);
    p.y = h * v * .5 - Math.max(0, v) ** 3 * (tuck * (1 - end) + .008 * a * sin(5 * u + seed))
      + b * (.009 * sin(4 * u + seed) + .003 * fold) + .006 * dart * v;
    // Ease both sides of each corner into a radius wider than the cord.
    // The same square-to-circle mapping rounds the shell and the piping.
    const r = tuck > .04 ? .034 : .023;
    const dx = Math.max(0, 1 - (1 - end) * w / (2 * r));
    const dy = Math.max(0, 1 - (1 - edge) * h / (2 * r));
    p.x -= Math.sign(u) * r * dx * (1 - Math.sqrt(1 - dy * dy * .4));
    p.y -= Math.sign(v) * r * dy * (1 - Math.sqrt(1 - dx * dx * .4));
    const twist = .007 * cos(6 * v + seed) * u + .009 * sin(5 * u + seed) * v;
    // Roll the welt toward the front of the cushion and compress the
    // filling just inside it. The cord follows this very same surface.
    const welt = (1 - fill) ** 2 * (1 - (u * v) ** 2);
    p.z = face * (.0025 + fill * loft) + twist + .019 * welt + .005 * crease;
    return .54 + .46 * fill ** .56 + .105 * fold + .16 * crease
      - .25 * Math.max(0, -v) ** 4 + .067 * ridge;
  }
  const geo = tailor(new T.BoxGeometry(2, 2, 2, across, down, 1), (p, uv, i) => {
    p.x = gather(p.x);
    p.y = gather(p.y);
    uv.setXY(i, .5 + .76 * x + p.x * w / 2, .5 + p.y * h / 2);
    return shape(p);
  }, false); // Keep the pinched edge crisp under the cord.
  const pillow = k.mesh(bed, material, geo, [x, base + h / 2 - .019, z]);
  pillow.rotation.set(-lean, .074 * sin(seed), .03 * cos(seed), "YXZ");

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
  k.pipe(pillow, cord, seam, tuck > .04 ? .0051 : .0037, true);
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
  const cotton = cloth(k, "linen", "#f7f1e7");
  // The head of the duvet is folded back over the fitted sheet. Keep the
  // front of the cuff slightly skew to the throw that lies across the foot.
  const cuff = x => .04 + .043 * sin(4 * x) - .012 * cos(9 * x) + .022 * x;
  const returnWidth = .245;
  const sideLength = .093;
  function wrinkles(x, z) {
    const edge = exp(-8 * abs(flat - abs(x)));
    const bias = sin(11 * x + 7 * z) + sin(9 * z - 6 * x);
    return .0045 * bias + .002 * sin(24 * x - 17 * z + 2 * bias)
      + edge * .006 * sin(48 * z + 18 * x + 3 * bias);
  }
  const core = new T.Vector3(flat, height - radius, depth - radius);
  const min = core.clone().negate();
  const normal = new T.Vector3();
  const mattress = new T.BoxGeometry(2, 2, 2, 44, 8, 48);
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
    const tuck = bell((abs(x) - .74) / .174) * pinch((abs(x) + .46 * y - .78) * 33);
    p.z += normal.z / radius * (.008 * tuck + .004 * sin(35 * x + 13 * y));
    // Project side grain along the fall of the sheet instead of stretching
    // a line of fibres over the vertical faces.
    if (mattress.attributes.normal.getX(i)) uv.setXY(i, z, y);
    else if (mattress.attributes.normal.getZ(i)) uv.setXY(i, x, y);
    else uv.setXY(i, x, z);
    const under = exp(-((Math.max(0, abs(x) - .51) / .16) ** 2) - ((z + .54) / .23) ** 2);
    const hem = Math.max(0, from - z, z - to);
    const shade = Math.max(0, abs(z - cuff(x) + returnWidth / 2) - returnWidth / 2,
      height - y - radius - sideLength);
    return 1 - .52 * under - .38 * exp(-hem * 32) - .25 * Math.max(0, -y / height)
      - .35 * exp(-shade * 31) + .09 * tuck;
  });
  k.mesh(bed, cotton, sheet);

  // Sample the rolled hem more closely at the free edge. A pair of
  // pressed seams and a narrow woven border follow the same cut down
  // the sides, where the cuff hangs clear of the mattress.
  const margin = [0, .006, .012, .015, .019, .026, .029, .034, .042];
  const border = margin.at(-1);
  const rows = margin.length - 1;
  const lengthToEdge = flat + quarterTurn * radius;
  const turnback = new T.BoxGeometry(2, 2, 2, 64, 4, 2 * rows);
  const linen = tailor(turnback, (p, uv, i) => {
    const { x: u, y: face } = p;
    const row = Math.round(rows * (1 - p.z));
    const back = margin[row] ?? border + (returnWidth - border) * (row - rows) / rows;
    const s = abs(u) * (lengthToEdge + sideLength);
    const angle = T.MathUtils.clamp((s - flat) / radius, 0, quarterTurn);
    const fall = Math.max(0, s - lengthToEdge);
    const x = Math.sign(u) * (Math.min(flat, s) + radius * sin(angle));
    const z = cuff(x) - back;
    const crease = pinch(30 * (z + .076 - .24 * x)) * bell((x - .26) / .37)
      + pinch(32 * (z + .22 + .25 * x)) * bell((x + .52) / .44);
    const seam = bell((back - .015) / .002) + bell((back - .029) / .002);
    const ridge = .026 + .008 * crease + .005 * sin(14 * u + 9 * z)
      + .012 * bell((back - returnWidth) / .042) - .003 * seam;
    const loft = (1 + sin(face * quarterTurn)) * ridge / 2 - .002;
    const round = cos(face * quarterTurn) * ridge / 2;
    p.x = x + Math.sign(u) * (loft * sin(angle) + fall * (.21 + .12 * sin(47 * z)));
    p.y = top - radius + (radius + loft) * cos(angle) - fall + wrinkles(x, z)
      - round * abs(u) ** 10;
    p.z = z + round * (1 - 2 * back / returnWidth);
    if (turnback.attributes.normal.getZ(i)) uv.setXY(i, u * lengthToEdge, .018 * face);
    else if (turnback.attributes.normal.getX(i)) uv.setXY(i, .018 * face, back);
    else uv.setXY(i, u * lengthToEdge, back);
    return .81 + .16 * face - .48 * seam + .11 * crease - .17 * bell(back / .006);
  });
  k.mesh(bed, cotton, linen);

  // Bend the two faces and the stitched returns together. Ease the hanging
  // ends out over the rail, letting each vertical pleat deepen below it.
  const length = lengthToEdge + .243;
  const blanket = new T.BoxGeometry(2, 2, 2, 100, 4, 42);
  const cover = tailor(blanket, (p, uv, i) => {
    const { x: u, y: face, z: v } = p;
    const s = abs(u) * length;
    const turn = Math.max(0, s - flat);
    const angle = Math.min(quarterTurn, turn / radius);
    const fall = turn - radius * angle;
    const hem = 1 - abs(v);
    const fold = sin(8 * v + 3 * u + 1.7 * cos(4 * v - 5 * u));
    const corner = T.MathUtils.smoothstep(abs(u), .69, .94) * T.MathUtils.smoothstep(v, .46, .92);
    const wave = (.018 * sin(7 * u + 2 * v) + .008 * sin(18 * u - 5 * v)) * (1 - .63 * corner);
    const along = (to - from) * (v + 1) / 2;
    const z = from + along + wave + .018 * u;
    const x = Math.sign(u) * (Math.min(flat, s) + radius * sin(angle));
    const tension = sin(14 * v + 2 * cos(13 * u) + 4 * u);
    // A fold begins at the turned edge or at the shoulder and runs
    // diagonally into the sheet. Paired ridges hold their own shadows.
    const pleat = pinch(9 * (v + .45 - .51 * u + .08 * sin(7 * u))) * bell((u + .52) / .57)
      + pinch(12 * (v - .17 + .92 * u)) * bell((u - .54) / .48)
      + pinch(10 * (u - .13 + .24 * v)) * bell((v + .7) / .56);
    const ridge = .011 * fold + .005 * tension + .004 * sin(27 * u + 5 * v + fold);
    const binding = bell((hem - .092) / .032);
    const loft = .036 + (ridge + .016 * pleat + .01 * exp(-12 * hem) - .006 * binding) * (1 - .7 * corner);
    const thickness = (sin(quarterTurn * face) + 1) * loft / 2 - .001;
    const lip = cos(quarterTurn * face) * loft / 2;
    // The full-width throw also turns over the foot. At the two corners
    // ease some of that length back into the side drop.
    const wrap = Math.max(0, z - foot + radius) * (1 - .62 * sin(angle) ** 2);
    const front = Math.min(quarterTurn, wrap / radius);
    const drop = wrap - front * radius;
    const overRail = rail * T.MathUtils.smoothstep(fall, 0, .13);
    const drape = overRail + fall * (.117 + (.073 * fold + .044 * tension + .06 * pleat) * (1 - .87 * corner));

    p.x = x + Math.sign(u) * (thickness * sin(angle) + drape);
    p.y = top - radius + (radius + thickness) * cos(angle) * cos(front)
      - fall - drop + wrinkles(x, z) + fall * wave * 4 - lip * Math.max(abs(u), sin(front));
    p.z = Math.min(z, foot - radius) + (radius + thickness * cos(angle)) * sin(front) + lip * v * cos(front);
    if (blanket.attributes.normal.getZ(i)) uv.setXY(i, u * length, -.016 * (face - 1));
    else if (blanket.attributes.normal.getX(i)) uv.setXY(i, .016 * face, along);
    else uv.setXY(i, u * length, along);
    return .74 + .22 * face + .095 * fold + .061 * tension + .19 * pleat
      - .19 * exp(-24 * hem) - .14 * binding;
  });
  k.mesh(bed, throwFabric, cover);
}
