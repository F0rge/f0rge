// Photo studies in metres. Only Biles and Kinita have published overall measurements.
// Delphine's outline and all internal details are estimates from the gallery views.
import * as THREE from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";

const V = THREE.Vector3;
const { sin, cos, PI, abs } = Math;

function piece(group, material, geometry, x = 0, y = 0, z = 0) {
  const mesh = new THREE.Mesh(geometry, material);
  mesh.position.set(x, y, z);
  group.add(mesh);
  return mesh;
}

function block(group, mat, x, y, z, width, height, depth, r = 0.003) {
  return piece(group, mat, new RoundedBoxGeometry(width, height, depth, 1, r), x, y, z);
}

// Keep the UV islands for leather grain, but average normals on their shared edges.
function sculpt(geo, deform) {
  const pos = geo.attributes.position;
  const colors = new THREE.BufferAttribute(new Float32Array(pos.count * 3), 3);
  const shared = new Map();
  const p = new V();
  for (let i = 0; i < pos.count; i++) {
    p.fromBufferAttribute(pos, i);
    // Only the boundaries of a box face can share normals with another island.
    if (
      geo.type !== "BoxGeometry" ||
      Number(abs(p.x) === 1) + Number(abs(p.y) === 1) + Number(abs(p.z) === 1) >= 2
    ) {
      const key = p.x + "/" + p.y + "/" + p.z;
      if (!shared.has(key)) shared.set(key, []);
      shared.get(key).push(i);
    }
    const shade = deform(p, i);
    pos.setXYZ(i, p.x, p.y, p.z);
    colors.setXYZ(i, shade, shade, shade);
  }
  geo.setAttribute("color", colors);
  geo.computeVertexNormals();
  const n = geo.attributes.normal;
  const temp = new V();
  for (const indices of shared.values()) {
    if (indices.length < 2) continue;
    p.set(0, 0, 0);
    for (const i of indices) p.add(temp.fromBufferAttribute(n, i));
    p.normalize();
    for (const i of indices) n.setXYZ(i, p.x, p.y, p.z);
  }
  return geo;
}

// Distribute extra vertices along the radiused edges, leaving a regular grid for
// the padding on the faces. Deform in flat pattern space before folding the shell.
function padded(w, h, d, r, [nx, ny, nz], shape) {
  const core = new V(w / 2 - r, h / 2 - r, d / 2 - r);
  const delta = new V();
  function distribute(value, count, half) {
    const t = Math.round(value * (count + 6)) / count;
    const flat = THREE.MathUtils.clamp(t, -1, 1);
    return flat * half + ((t - flat) * count * r) / 6;
  }
  const geo = new THREE.BoxGeometry(2, 2, 2, nx + 6, ny + 6, nz + 6);
  return sculpt(geo, (p, i) => {
    p.set(distribute(p.x, nx, core.x), distribute(p.y, ny, core.y), distribute(p.z, nz, core.z));
    delta.copy(p);
    p.x = THREE.MathUtils.clamp(p.x, -core.x, core.x);
    p.y = THREE.MathUtils.clamp(p.y, -core.y, core.y);
    p.z = THREE.MathUtils.clamp(p.z, -core.z, core.z);
    delta.sub(p).setLength(r);
    p.add(delta);
    // Project the unbent cutting pattern. Avoid stretching the same patch
    // of grain across panels with very different dimensions.
    const n = geo.attributes.normal;
    geo.attributes.uv.setXY(i, (n.getX(i) ? p.z : p.x) / 0.24, (n.getY(i) ? p.z : p.y) / 0.24);
    return shape(p);
  });
}

function welt(group, material, points, radius, closed = false) {
  const path = new THREE.CatmullRomCurve3(points, closed);
  const length = path.getLength();
  const tube = new THREE.TubeGeometry(
    path,
    Math.max(points.length, Math.ceil(length / 0.011)),
    radius,
    6,
    closed,
  );
  const uv = tube.attributes.uv;
  for (let i = 0; i < uv.count; i++)
    uv.setXY(i, (uv.getX(i) * length) / 0.24, (uv.getY(i) * radius * 2 * PI) / 0.24);
  const colors = new Float32Array(tube.attributes.position.count * 3).fill(0.69);
  tube.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  return piece(group, material, tube);
}

// Each stitch is a short raised length of thread interrupted by a needle hole.
function topstitch(group, material, points, closed = false) {
  if (!material) return;
  const path = new THREE.CatmullRomCurve3(points, closed);
  const count = 2 * Math.ceil(path.getLength() / 0.0048);
  const tube = new THREE.TubeGeometry(path, count, 0.00049, 3, closed);
  tube.setIndex(Array.from(tube.index.array).filter((_, i) => i % 36 < 18));
  piece(group, material, tube);
}

// Edge gathers sit at different positions and depths on every pillow. Each
// crease fans inwards from the sewn edge and tapers into the padded centre.
// The piping follows the same deformation as the cover.
function pillow(group, mat, thread, x, y, z, w, h, d, yaw, lean, tilt = 0) {
  const r = 0.031;
  const seed = x * 14 + z * 9 + w;
  const small = w < 0.45;
  function fill(p) {
    const u = (2 * p.x) / w,
      v = (2 * p.y) / h;
    const a = Math.max(0, 1 - u * u),
      b = Math.max(0, 1 - v * v);
    const side = seed + Math.sign(u) * 2.1,
      edge = seed * 0.4 + Math.sign(v) * 1.6;
    const du = ((1 - abs(u)) * w) / 2,
      dv = ((1 - abs(v)) * h) / 2;
    const foldV = sin(21 * v + side + 5 * sin(5 * v + side) + du * (32 * v + 17));
    const foldU = sin(29 * u + edge + 3 * cos(8 * u - edge) + dv * (38 * u - 11));
    const creaseV = Math.exp(-du * 21) * (0.37 + 0.63 * v * v) * (Math.pow((1 + foldV) * 0.5, 4) - 0.24);
    const creaseU = Math.exp(-dv * 28) * (0.32 + 0.68 * u * u) * (Math.pow((1 + foldU) * 0.5, 4) - 0.24);
    const pinch = creaseV + 0.62 * creaseU;
    const corner = Math.max(0, abs(u * v) - 0.55);
    const tension = Math.exp(-((du - dv * 0.6) ** 2) / 0.00018) * corner;
    const loft = 0.3 + 0.12 * (a + b) + 1.08 * (a * b) ** 0.53;
    p.z *= loft - 0.222 * pinch - 0.231 * tension;
    // Let the filling compress in shallow waves just above the seat.
    p.z += 0.0044 * sin(31 * u + seed + 8 * v) * Math.exp(-7 * (1 + v)) * a;
    p.z += 0.009 * sin(3 * u + seed) * v + 0.006 * cos(4 * v + side * 0.08) * u;
    p.x *= 1 - (small ? 0.068 : 0.035) * b + 0.008 * creaseV;
    p.y *= 1 - (small ? 0.08 : 0.067) * a + 0.016 * sin(4 * u + seed) * a + 0.01 * creaseU;
    p.y += 0.005 * sin(2 * u + seed) * b;
    return 0.985 - 0.26 * pinch - 0.2 * tension - 0.32 * Math.max(0, -v) ** 4;
  }
  const cushion = piece(group, mat, padded(w, h, d, r, [w > 0.6 ? 50 : 40, 36, 4], fill), x, y, z);
  cushion.rotation.set(lean, yaw, tilt, "YXZ");
  const loop = [];
  for (let i = 0; i < 4; i++) {
    const cx = (w / 2 - r) * (i === 0 || i === 3 ? 1 : -1);
    const cy = (h / 2 - r) * (i < 2 ? 1 : -1);
    for (let j = 0; j <= 5; j++) {
      const t = ((i + j / 5) * PI) / 2;
      loop.push(new V(cx + r * cos(t), cy + r * sin(t), 0));
    }
    const last = loop.at(-1);
    const steps = i % 2 ? 36 : w > 0.6 ? 50 : 40;
    for (let j = 1; j < steps; j++) {
      loop.push(
        last.clone().add(new V(i % 2 ? 0 : (-2 * cx * j) / steps, i % 2 ? (-2 * cy * j) / steps : 0, 0)),
      );
    }
  }
  const stitching = loop.map((point) => {
    const p = point.clone();
    p.z = 0.009;
    fill(p);
    return p;
  });
  loop.forEach(fill);
  welt(cushion, mat, loop, 0.00195, true);
  topstitch(cushion, thread, stitching, true);
}

// Seam on a padded piece from the lower face, over the front radius and
// across the seat. The points follow the same profile used by padded().
function frontSeam(x, h, d, r) {
  const front = d / 2,
    top = h / 2;
  const points = [];
  for (let i = 0; i <= 7; i++) points.push(new V(x, (top - r) * (i / 3.5 - 1), front));
  for (let i = 1; i <= 8; i++) {
    const angle = (i * PI) / 16;
    points.push(new V(x, top - r + r * sin(angle), front - r + r * cos(angle)));
  }
  for (let i = 1; i <= 18; i++) points.push(new V(x, top, (front - r) * (1 - i / 9)));
  return points;
}

function delphineSofa({ sofa, walnut, leg, threadSofa }) {
  const group = new THREE.Group();
  // Face veneer and edge banding are cut along the panel's long side.
  // End dividers have vertical grain, as in the walnut shelf detail.
  function wood(x, y, z, w, h, d) {
    const geometry = new RoundedBoxGeometry(w, h, d, 2, 0.0023);
    const { position, uv } = geometry.attributes;
    for (let i = 0; i < position.count; i++) {
      const side = Math.floor((i * 3) / position.count);
      const u = side === 0 ? position.getZ(i) : position.getX(i);
      const v = side === 1 ? position.getZ(i) : position.getY(i);
      const vertical = side === 1 ? d > w : h > 0.1 && w < 0.04;
      uv.setXY(i, (vertical ? v : u) / 1.15 + x * 0.36, (vertical ? u : v) / 0.62 + z * 0.84 + y);
    }
    piece(group, walnut, geometry, x, y, z);
  }
  function upholstered(x, y, z, w, h, d) {
    function panel(p) {
      const u = (p.x * 2) / w,
        v = (p.y * 2) / h,
        t = (p.z * 2) / d;
      p.y += 0.005 * (1 - u * u) * (1 - t * t) * v;
      p.z += 0.004 * (1 - u * u) * (1 - v * v) * t;
      return 0.98 - 0.24 * Math.max(0, -v) ** 4;
    }
    const body = padded(w, h, d, 0.022, [7, 7, 9], panel);
    const cover = piece(group, sofa, body, x, y, z);
    if (h < 0.1) return;
    for (const sign of [-1, 1]) {
      const tall = w < d;
      const rim = frontSeam(sign * ((tall ? d : w) / 2 - 0.018), h, tall ? w : d, 0.022);
      for (const point of rim) {
        // Follow the curved corner through to the side return.
        if (tall) point.set(point.z, point.y, point.x);
        panel(point);
      }
      welt(cover, sofa, rim, 0.00185);
    }
  }
  function base(x, z, w, d) {
    upholstered(x, 0.123, z, w - 0.005, 0.058, d - 0.005);
    for (const sx of [-1, 1])
      for (const sz of [-1, 1]) {
        piece(
          group,
          leg,
          new THREE.CylinderGeometry(0.021, 0.016, 0.096, 14),
          x + sx * (w / 2 - 0.107),
          0.048,
          z + sz * (d / 2 - 0.107),
        );
      }
  }
  base(-1.825, 0, 1.05, 2.9);
  base(-0.245, -0.925, 2.11, 1.05);
  base(1.58, -0.24, 1.54, 2.42);

  function seat(x, z, w, d, channels, yaw = 0) {
    const radius = 0.045,
      half = (w - 0.002) / 2 - radius;
    function fill(p) {
      const u = p.x / half,
        v = p.y / 0.1235,
        t = (2 * p.z) / d;
      const angle = ((u + 1) * PI * channels) / 2;
      const stitched = channels && abs(u) < 0.995;
      const seam = stitched ? Math.pow(abs(cos(angle)), 64) : 0;
      if (stitched) p.x -= (0.68 * sin(2 * angle) * half) / (PI * channels);
      const loft = Math.max(0, 1 - u * u) * (1 - t * t);
      const rise = stitched ? 0.009 * abs(sin(angle)) ** 0.81 - 0.004 * seam : 0;
      // The cover pulls in towards the needle line. Leave a slight variation
      // between channels and ease out the gathers away from the back cushions.
      const loose =
        0.0016 * sin(16 * u + 3 * t + x) * sin(6 * t + u * 4) +
        0.0028 * sin(42 * u + 11 * t + sin(7 * u)) * Math.exp(-6 * (1 + t));
      const pull = seam * sin(41 * t + u * 16) * 0.0007;
      p.y += (0.011 * loft + rise + loose * loft + pull) * Math.max(0, v);
      p.z += (0.68 * rise + 0.0016 * sin(17 * u + v * 5) * (1 - v * v)) * t;
      p.x += 0.0017 * sin(7 * t + u * 3 + x) * Math.max(0, 1 - u * u);
      return 1 - 0.34 * seam - 0.21 * Math.max(0, -v) ** 4 - 0.32 * Math.max(0, -t) ** 2;
    }
    const body = padded(w - 0.002, 0.247, d - 0.002, radius, [channels ? 12 * channels : 36, 8, 30], fill);
    const cover = piece(group, sofa, body, x, 0.2745, z);
    cover.rotation.y = yaw;
    for (let j = 1; j < channels; j++) {
      const seamX = half * ((2 * j) / channels - 1);
      const line = frontSeam(seamX, 0.247, d - 0.002, radius);
      const next = frontSeam(seamX + half / (6 * channels), 0.247, d - 0.002, radius);
      line.forEach(fill);
      next.forEach(fill);
      welt(cover, sofa, line, 0.00145);
      topstitch(
        cover,
        threadSofa,
        line.map((p, i) =>
          p
            .clone()
            .lerp(next[i], 0.56)
            .add(new V(0, 0.00013, 0.00013)),
        ),
      );
    }
  }
  seat(-1.73, -0.835, 0.86, 0.87, 0);
  seat(-1.73, 0.435, 1.67, 0.86, 8, PI / 2);
  seat(-0.805, -0.835, 0.99, 0.87, 5);
  seat(0.25, -0.925, 1.12, 1.05, 0);
  seat(1.47, 0.13, 1.06, 1.32, 5, -PI / 2);

  upholstered(-2.255, 0.415, -0.09, 0.19, 0.535, 2.72);
  upholstered(-1.23, 0.415, -1.36, 1.86, 0.535, 0.18);
  upholstered(-1.66, 0.372, 1.36, 0.72, 0.45, 0.18);
  upholstered(2.24, 0.38, 0.13, 0.22, 0.46, 1.06);
  upholstered(1.985, 0.274, 0.815, 0.73, 0.25, 0.31);

  // Loose backs, two small scatter cushions, and the chaise's cylindrical bolster.
  pillow(group, sofa, threadSofa, -2.046, 0.606, 0.834, 0.865, 0.47, 0.171, PI / 2, -0.24, 0.018);
  pillow(group, sofa, threadSofa, -2.046, 0.61, -0.036, 0.87, 0.465, 0.166, PI / 2, -0.22, -0.013);
  pillow(group, sofa, threadSofa, -2.052, 0.6, -0.823, 0.702, 0.445, 0.141, PI / 2, -0.17);
  pillow(group, sofa, threadSofa, -1.667, 0.601, -1.157, 0.731, 0.45, 0.138, 0, -0.2);
  pillow(group, sofa, threadSofa, -0.804, 0.609, -1.15, 0.99, 0.47, 0.169, 0, -0.25, -0.022);
  pillow(group, sofa, threadSofa, -1.796, 0.576, -0.897, 0.41, 0.416, 0.142, 0.75, -0.25, 0.038);
  pillow(group, sofa, threadSofa, -1.726, 0.573, 1.097, 0.407, 0.405, 0.143, 2.46, -0.39, 0.186);
  pillow(group, sofa, threadSofa, 2.009, 0.554, 0.132, 1.018, 0.409, 0.174, -PI / 2, -0.24);
  const ends = [
    [0, 0.416],
    [0.038, 0.415],
    [0.05, 0.413],
    [0.054, 0.41],
    [0.056, 0.403],
  ];
  const profile = [...ends.map(([r, y]) => [r, -y]), ...ends.reverse()];
  const bolster = new THREE.LatheGeometry(
    profile.map(([r, y]) => new THREE.Vector2(r, y)),
    40,
  );
  const uv = bolster.attributes.uv;
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, (uv.getX(i) * 0.056 * 2 * PI) / 0.24, bolster.attributes.position.getY(i) / 0.24);
  }
  const roll = piece(
    group,
    sofa,
    sculpt(bolster, () => 0.96),
    2.198,
    0.666,
    0.125,
  );
  roll.rotation.x = PI / 2;
  for (const s of [-1, 1]) {
    const line = Array.from(
      { length: 48 },
      (_, i) => new V(0.054 * cos((i * PI) / 24), s * 0.41, 0.054 * sin((i * PI) / 24)),
    );
    welt(roll, sofa, line, 0.0016, true);
  }

  // Open end shelves, divided front shelf, and the recessed tray in the corner.
  wood(-2.185, 0.386, 1.36, 0.329, 0.025, 0.18);
  wood(-2.185, 0.164, 1.36, 0.329, 0.024, 0.18);
  wood(-2.185, 0.273, 1.281, 0.329, 0.2, 0.022);
  for (const x of [-2.338, -2.034]) wood(x, 0.273, 1.36, 0.022, 0.2, 0.18);
  wood(1.215, 0.391, 0.815, 0.81, 0.027, 0.31);
  wood(1.215, 0.162, 0.815, 0.81, 0.022, 0.31);
  wood(1.215, 0.274, 0.673, 0.81, 0.205, 0.026);
  for (const x of [1.052, 1.323]) wood(x, 0.274, 0.82, 0.02, 0.205, 0.3);
  wood(1.58, 0.166, -0.925, 1.54, 0.03, 1.05);
  for (const x of [0.826, 1.494, 2.334]) wood(x, 0.287, -0.925, 0.032, 0.216, 1.05);
  for (const z of [-1.433, -0.417]) wood(1.152, 0.287, z, 0.625, 0.216, 0.034);
  wood(1.152, 0.4, -0.643, 0.684, 0.023, 0.485);
  wood(1.93, 0.386, -0.925, 0.84, 0.026, 1.05);
  wood(1.925, 0.28, -1.433, 0.83, 0.208, 0.034);
  wood(1.925, 0.28, -0.417, 0.83, 0.208, 0.034);
  return group;
}

function bilesChair({ chair, leg, chrome, brushed, threadChair }) {
  const group = new THREE.Group();
  // The barrel is cut away at the front. Sweep the entire padded panel so
  // the top, both front faces and piping all stay continuous through the bend.
  const length = 1.5;
  const height = 0.543;
  function bend(p) {
    const angle = p.x / 0.384;
    const v = (2 * p.y) / height,
      t = p.z / 0.054;
    const gather = sin(48 * angle + v * 5) * sin(20 * angle - 3 * v) * Math.exp(-21 * (1 - abs(v)));
    const radius = 0.379 - p.z + 0.007 * (1 - v * v) - 0.02 * Math.max(0, -v) ** 2 + 0.0013 * gather;
    p.y += 0.005 * (1 - t * t) * v + 0.0016 * gather;
    p.x = sin(angle) * radius;
    p.z = -cos(angle) * radius;
    p.y += 0.382 + 0.012 * cos(angle);
    return 0.98 - 0.12 * t - 0.16 * Math.max(0, -v) ** 2;
  }
  const shell = padded(length, height, 0.108, 0.025, [132, 13, 6], bend);
  piece(group, chair, shell);
  for (const z of [-0.033, 0.045]) {
    const line = [];
    const offset = z < 0 ? 0 : 0.003;
    for (let i = 0; i <= 10; i++) line.push(new V(-0.75 + offset, -0.247 + (0.493 * i) / 10, z));
    for (let i = 1; i < 6; i++) {
      const a = (i * PI) / 12;
      line.push(new V(-0.725 - (0.025 - offset) * cos(a), 0.246 + (0.025 - offset) * sin(a), z));
    }
    for (let i = 0; i <= 96; i++) line.push(new V(-0.725 + (1.45 * i) / 96, 0.271 - offset, z));
    for (let i = 1; i < 6; i++) {
      const a = (i * PI) / 12;
      line.push(new V(0.725 + (0.025 - offset) * sin(a), 0.246 + (0.025 - offset) * cos(a), z));
    }
    for (let i = 0; i <= 10; i++) line.push(new V(0.75 - offset, 0.246 - (0.493 * i) / 10, z));
    line.forEach(bend);
    welt(group, chair, line, 0.0032);
  }

  // Slightly tapered seat drum, rounded seat lip and recessed swivel foot.
  const profile = [
    [0, 0.031],
    [0.288, 0.031],
    [0.303, 0.034],
    [0.316, 0.043],
    [0.321, 0.06],
    [0.331, 0.16],
    [0.335, 0.29],
    [0.334, 0.347],
    [0.3302, 0.3638],
    [0.33, 0.3641],
    [0.321, 0.375],
    [0.302, 0.382],
    [0.245, 0.392],
    [0.128, 0.401],
    [0, 0.404],
  ];
  const drum = new THREE.LatheGeometry(
    profile.map(([r, y]) => new THREE.Vector2(r, y)),
    128,
  );
  const drumUV = drum.attributes.uv;
  for (let i = 0; i < drumUV.count; i++) {
    const y = drum.attributes.position.getY(i);
    if (y >= 0.364)
      drumUV.setXY(i, drum.attributes.position.getX(i) / 0.24, drum.attributes.position.getZ(i) / 0.24);
    else drumUV.setXY(i, (drumUV.getX(i) * 2.28) / 0.24, y / 0.24);
  }
  piece(
    group,
    chair,
    sculpt(drum, (p) => {
      if (p.z < 0) p.z *= 1.34;
      p.z += 0.105;
      const side = Math.max(0, 1 - Math.hypot(p.x, p.z) / 0.32);
      const contact = Math.max(0, 1 - Math.max(0, p.z + 0.08) * 5);
      return 0.99 - contact * (0.36 + 0.22 * side) - 0.25 * Math.max(0, 1 - p.y / 0.18);
    }),
  );
  const lip = Array.from({ length: 92 }, (_, i) => {
    const angle = (2 * PI * i) / 92;
    const z = 0.33 * cos(angle);
    return new V(0.33 * sin(angle), 0.364, 0.105 + (z < 0 ? 1.34 * z : z));
  });
  welt(group, chair, lip, 0.0027, true);
  topstitch(
    group,
    threadChair,
    lip.map((p) => new V(p.x * 1.005, 0.359, 0.105 + (p.z - 0.105) * 1.005)),
    true,
  );
  const ring = [
    [0, 0.011],
    [0.308, 0.011],
    [0.3095, 0.0116],
    [0.31, 0.013],
    [0.31, 0.032],
    [0.3095, 0.033],
    [0.308, 0.034],
    [0, 0.034],
  ];
  piece(
    group,
    brushed ?? chrome,
    new THREE.LatheGeometry(
      ring.map(([r, y]) => new THREE.Vector2(r, y)),
      120,
    ),
    0,
    0,
    0.09,
  );
  piece(group, leg, new THREE.CylinderGeometry(0.281, 0.281, 0.012, 60), 0, 0.006, 0.09);
  pillow(group, chair, threadChair, 0, 0.59404, -0.175, 0.491, 0.463, 0.121, 0.008, -0.248, 0.004);
  return group;
}

function kinitaTable({ chrome, glass, glassEdge, leg }) {
  const group = new THREE.Group();
  const rail = 0.016;
  function bar(start, end) {
    const a = new V(...start),
      b = new V(...end);
    const mid = a.clone().lerp(b, 0.5);
    const steel = piece(
      group,
      chrome,
      new RoundedBoxGeometry(a.distanceTo(b), rail, rail, 3, 0.00115),
      mid.x,
      mid.y,
      mid.z,
    );
    const direction = b.sub(a);
    if (direction.z === 0) steel.rotation.z = Math.atan2(direction.y, direction.x);
    else steel.rotation.set(-Math.atan2(direction.y, direction.z), -PI / 2, 0);
  }
  for (const s of [-1, 1]) {
    for (const y of [0.008, 0.3805]) {
      bar([-0.599, y, s * 0.291], [0.599, y, s * 0.291]);
      bar([s * 0.591, y, -0.283], [s * 0.591, y, 0.283]);
    }
    for (const z of [-0.291, 0.291]) bar([s * 0.591, 0.016, z], [s * 0.591, 0.3725, z]);

    // The skewed branches meet at unequal heights along each face.
    const long = (x, y) => [s * x, y, s * 0.291];
    bar(long(-0.586, 0.282), long(0.127, 0.011));
    bar(long(-0.493, 0.014), long(-0.332, 0.186));
    bar(long(-0.049, 0.078), long(0.321, 0.233));
    bar(long(0.06, 0.378), long(0.586, 0.087));
    const short = (z, y) => [s * 0.591, y, s * z];
    bar(short(0.185, 0.011), short(-0.286, 0.258));
    bar(short(-0.081, 0.15), short(0.213, 0.376));
  }
  for (const x of [-0.568, 0.568])
    for (const z of [-0.291, 0.291]) {
      piece(group, leg, new THREE.CylinderGeometry(0.006, 0.006, 0.0015, 28), x, 0.38925, z);
    }
  piece(group, glass, new RoundedBoxGeometry(1.199, 0.01, 0.599, 3, 0.00135), 0, 0.395, 0);
  for (const s of [-1, 1]) {
    block(group, glassEdge, 0, 0.395, s * 0.2995, 1.199, 0.008, 0.001, 0.00044);
    block(group, glassEdge, s * 0.5995, 0.395, 0, 0.001, 0.008, 0.6, 0.00044);
  }
  return group;
}

// Reuse the exact padded vertices and baked colours during orbit. Every
// adjoining face keeps matching edges, including the three edge-radius rings.
// A second, smaller index buffer is enough, with no second set of vertices.
function orbitMesh(meshes, full) {
  const index = [];
  let offset = 0;
  for (const geo of meshes) {
    if (geo.type === "BoxGeometry") {
      const { widthSegments: x, heightSegments: y, depthSegments: z } = geo.parameters;
      for (const [w, h] of [
        [z, y],
        [z, y],
        [x, z],
        [x, z],
        [x, y],
        [x, y],
      ]) {
        const next = (i, n) => (i < 3 || i >= n - 3 ? i + 1 : Math.min(i + 3, n - 3));
        for (let v = 0; v < h; v = next(v, h)) {
          const row = offset + v * (w + 1),
            below = offset + next(v, h) * (w + 1);
          for (let u = 0; u < w; u = next(u, w)) {
            const end = next(u, w);
            index.push(row + u, below + u, row + end, below + u, below + end, row + end);
          }
        }
        offset += (w + 1) * (h + 1);
      }
    } else {
      if (geo.type !== "TubeGeometry") for (const i of geo.index.array) index.push(i + offset);
      offset += geo.attributes.position.count;
    }
  }
  const motion = new THREE.BufferGeometry();
  motion.attributes = full.attributes;
  motion.setIndex(index);
  return motion;
}

function batch(group, name, fine) {
  const parts = new Map();
  group.updateMatrixWorld(true);
  group.traverse((mesh) => {
    if (!mesh.isMesh) return;
    const { material, geometry } = mesh;
    if (!parts.has(material)) parts.set(material, []);
    parts.get(material).push(geometry.applyMatrix4(mesh.matrixWorld));
  });
  group.clear();
  group.name = name;
  for (const [material, meshes] of parts) {
    const full = meshes.length === 1 ? meshes[0] : mergeGeometries(meshes);
    const mesh = piece(group, material, full);
    if (!fine && meshes.some((g) => g.type === "BoxGeometry")) mesh.userData.orbit = orbitMesh(meshes, full);
  }
  return group;
}

export function furniture(materials, fine) {
  materials.sofa.vertexColors = true;
  materials.chair.vertexColors = true;
  return {
    delphine: batch(delphineSofa(materials), "Delphine", fine),
    biles: batch(bilesChair(materials), "Biles", fine),
    kinita: batch(kinitaTable(materials), "Kinita", fine),
  };
}
