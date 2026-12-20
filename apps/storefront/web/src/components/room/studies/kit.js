import * as T from "three";

// A sewn cover has separate UV islands, but its surface normal should turn
// continuously over the roll. Average only coincident points after shaping.
export function smoothNormals(geometry) {
  geometry.computeVertexNormals();
  const { position, normal } = geometry.attributes;
  const first = new Map(), shared = new Map();
  const p = new T.Vector3(), sum = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(position, i).multiplyScalar(1e6).round();
    const key = p.x + "/" + p.y + "/" + p.z;
    const index = first.get(key);
    if (index === undefined) first.set(key, i);
    else {
      if (!shared.has(index)) shared.set(index, [index]);
      shared.get(index).push(i);
    }
  }
  for (const indices of shared.values()) {
    sum.set(0, 0, 0);
    for (const i of indices) sum.add(p.fromBufferAttribute(normal, i));
    sum.normalize();
    for (const i of indices) normal.setXYZ(i, sum.x, sum.y, sum.z);
  }
  return geometry;
}

// Custom images, e.g. a painted canvas or a patterned inset, still occupy the
// complete face. Stock finishes have a known tile size in metres.
function mapping(paint) {
  if (!paint.map?.userData?.metres) return "image";
  return paint.name === "wood" ? "grain" : "metric";
}

function panel(size, r, soft, mode) {
  // Indexed grids leave one quad across each flat panel and concentrate
  // detail on the radius. Padded faces need enough rows for the crown too.
  const roll = !r ? 0 : r < .004 ? 2 : 3;
  const flat = size.map(side => soft ? 2 * T.MathUtils.clamp(Math.ceil((side - 2 * r) / .09), 1, 10) : 1);
  const steps = flat.map(n => n + 2 * roll);
  const box = new T.BoxGeometry(...size, ...steps);
  if (!r && mode === "image" && !soft) return box;
  const { position, normal, uv } = box.attributes;
  const inner = new T.Vector3(), delta = new T.Vector3(), p = new T.Vector3();
  const crown = Math.min(.017, Math.min(...size) * .075);
  const arc = axis => inner.getComponent(axis) + r * Math.atan(delta.getComponent(axis));
  const span = axis => size[axis] - (2 - Math.PI / 2) * r;
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(position, i);
    const across = normal.getX(i) ? 2 : 0;
    const up = normal.getY(i) ? 2 : 1;
    for (let axis = 0; axis < 3; axis++) {
      const row = Math.round(2 * p.getComponent(axis) * steps[axis] / size[axis]);
      const t = T.MathUtils.clamp(row, -flat[axis], flat[axis]);
      inner.setComponent(axis, t * (size[axis] / 2 - r) / flat[axis]);
      delta.setComponent(axis, roll ? (row - t) / (2 * roll) : 0);
    }
    // Unroll each rounded edge into the cutting pattern. Run veneer along
    // the long side of the panel, including the narrow vertical dividers.
    const u = arc(across), v = arc(up);
    if (mode === "image") {
      const flip = normal.getZ(i) < 0 || normal.getX(i) > 0;
      uv.setXY(i, .5 + (flip ? -u : u) / span(across), .5 + (normal.getY(i) > 0 ? -v : v) / span(up));
    } else if (mode === "grain" && size[up] > size[across]) {
      uv.setXY(i, v, u);
    } else {
      uv.setXY(i, u, v);
    }
    if (r) {
      delta.normalize();
      normal.setXYZ(i, delta.x, delta.y, delta.z);
    }
    p.copy(inner).addScaledVector(delta, r);
    if (soft) {
      const x = 2 * p.x / size[0], y = 2 * p.y / size[1], z = 2 * p.z / size[2];
      p.x += crown * x * (1 - y * y) * (1 - z * z);
      p.y += crown * y * (1 - z * z) * (1 - x * x);
      p.z += crown * z * (1 - x * x) * (1 - y * y);
    }
    position.setXYZ(i, p.x, p.y, p.z);
  }
  return soft ? smoothNormals(box) : box;
}

function post(top, bottom, height, sides, mode, polish) {
  // Roll the rim of turned hardware into the two caps, so the narrow
  // highlight follows the edge as the camera moves around it.
  const bevel = polish && sides >= 16 ? Math.min(.0014, top * .1, bottom * .1, height * .15) : 0;
  const rows = bevel ? 3 : 1;
  const geo = new T.CylinderGeometry(top - bevel, bottom - bevel, height, sides, rows);
  const { position, normal, uv } = geo.attributes;
  const count = (rows + 1) * (sides + 1);
  const length = Math.PI * (top + bottom);
  for (let i = 0; i < count; i++) {
    const row = Math.floor(i / (sides + 1));
    if (bevel) {
      const sign = row < 2 ? 1 : -1;
      if (row === 0 || row === rows) normal.setXYZ(i, 0, sign, 0);
      else {
        const angle = 2 * Math.PI * uv.getX(i);
        const radius = sign > 0 ? top : bottom;
        position.setXYZ(i, radius * Math.sin(angle), sign * (height / 2 - bevel), radius * Math.cos(angle));
      }
    }
    if (mode === "image") continue;
    const u = uv.getX(i) * length, v = position.getY(i);
    if (mode === "grain") uv.setXY(i, v, u);
    else uv.setXY(i, u, v);
  }
  if (mode !== "image") {
    for (let i = count; i < uv.count; i++) uv.setXY(i, position.getZ(i), position.getX(i));
  }
  return geo;
}

function scaleUV(geo, width, height) {
  const { uv } = geo.attributes;
  for (let i = 0; i < uv.count; i++) uv.setXY(i, uv.getX(i) * width, uv.getY(i) * height);
  return geo;
}

// Local metres. +Y is up, +Z is the front. Share geometry and materials
// within one visit so repeated cushions, hardware and chairs stay inexpensive.
export function kit(material) {
  const cache = new Map();
  function shape(key, create) {
    if (!cache.has(key)) cache.set(key, create());
    return cache.get(key);
  }

  function group(parent) {
    const node = new T.Group();
    parent?.add(node);
    return node;
  }

  function mesh(parent, paint, geometry, at = [0, 0, 0]) {
    // The last ring of a lathe inherits the profile segment's length.
    // Preserve the supplied directions, including hand-shaped profiles.
    if (geometry.type === "LatheGeometry") geometry.normalizeNormals();
    const node = new T.Mesh(geometry, paint);
    node.position.set(...at);
    node.castShadow = !paint.transparent;
    node.receiveShadow = true;
    parent.add(node);
    return node;
  }

  function block(soft) {
    return (parent, paint, size, at, radius = soft ? .075 : 0) => {
      const r = Math.min(radius, Math.min(...size) * .49);
      const mode = mapping(paint);
      const geometry = shape(`box-${size}-${r}-${soft}-${mode}`, () => panel(size, r, soft, mode));
      return mesh(parent, paint, geometry, at);
    };
  }

  function cylinder(parent, paint, top, bottom, height, at, sides = 48) {
    // Reflective glass uses the same lighting control as metal, but its
    // turned profile and UVs must keep the original square-cut ends.
    const mode = mapping(paint), polish = !paint.transparent && paint.metalness > .4;
    const geo = shape(`post-${top}-${bottom}-${height}-${sides}-${mode}-${polish}`,
      () => post(top, bottom, height, sides, mode, polish));
    return mesh(parent, paint, geo, at);
  }

  function rod(parent, paint, a, b, radius, sides = 12) {
    const direction = new T.Vector3(...b).sub(new T.Vector3(...a));
    const centre = a.map((v, i) => (v + b[i]) / 2);
    const post = cylinder(parent, paint, radius, radius, direction.length(), centre, sides);
    post.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), direction.normalize());
    return post;
  }

  function pipe(parent, paint, points, radius, closed = false) {
    const curve = new T.CatmullRomCurve3(points.map((p) => new T.Vector3(...p)), closed);
    const length = curve.getLength();
    const steps = Math.max(20, points.length * 2, Math.ceil(length / .016));
    const tube = new T.TubeGeometry(curve, steps, radius, radius < .004 ? 6 : 8, closed);
    if (mapping(paint) !== "image") scaleUV(tube, length, 2 * Math.PI * radius);
    return mesh(parent, paint, tube);
  }

  function ball(parent, paint, size, at) {
    const metric = mapping(paint) !== "image";
    const geo = shape(metric ? `ball-${size}` : "ball", () => {
      const sphere = new T.SphereGeometry(.5, 32, 24);
      return metric ? scaleUV(sphere, Math.PI * (size[0] + size[2]) / 2, Math.PI * size[1] / 2) : sphere;
    });
    const node = mesh(parent, paint, geo, at);
    node.scale.set(...size);
    return node;
  }

  return { group, mesh, mat: material, box: block(false), pillow: block(true), ball, cylinder, rod, pipe };
}
