import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";

// P61602 Chela. The 260 × 120 cm top is specified, height estimated at 76 cm.
function pedestal() {
  const shape = new T.Shape();
  shape.moveTo(-.28, -.2);
  // One concave face and its rolled return, repeated around a three-point base.
  for (let i = 0; i < 3; i++) {
    const a = i * Math.PI * 2 / 3;
    const turn = (x, y) => [x * Math.cos(a) - y * Math.sin(a), x * Math.sin(a) + y * Math.cos(a)];
    shape.bezierCurveTo(...turn(-.1, -.104), ...turn(.1, -.104), ...turn(.28, -.2));
    const end = i === 2 ? [-.28, -.2] : turn(.14 + .1 * Math.sqrt(3), .1 - .14 * Math.sqrt(3));
    shape.bezierCurveTo(...turn(.345, -.235), ...turn(.376, -.187), ...end);
  }
  shape.closePath();
  const solid = new T.ExtrudeGeometry(shape, {
    depth: .739, bevelThickness: .002, bevelSize: .002, bevelSegments: 3, curveSegments: 30,
  });
  // Weld the extruded strip for an uninterrupted reflection across each bend.
  solid.deleteAttribute("uv");
  solid.deleteAttribute("normal");
  const shell = mergeVertices(solid);
  shell.computeVertexNormals();
  return shell.rotateX(-Math.PI / 2);
}

export function main(k) {
  const table = k.group();
  const gold = k.mat("chrome", "#f7cd79");
  const shell = pedestal();
  for (const x of [-.61, .61]) k.mesh(table, gold, shell, [x, .002, .07]);

  const outline = new T.Shape();
  outline.moveTo(-1.25, -.6);
  outline.lineTo(1.25, -.6);
  outline.absarc(1.25, -.55, .05, -Math.PI / 2, 0);
  outline.lineTo(1.3, .55);
  outline.absarc(1.25, .55, .05, 0, Math.PI / 2);
  outline.lineTo(-1.25, .6);
  outline.absarc(-1.25, .55, .05, Math.PI / 2, Math.PI);
  outline.lineTo(-1.3, -.55);
  outline.absarc(-1.25, -.55, .05, Math.PI, 1.5 * Math.PI);
  // Through the edge the optical path is much longer, giving a deep green tint.
  const slab = new T.ExtrudeGeometry(outline, { depth: .017, bevelEnabled: false });
  slab.rotateX(-Math.PI / 2);
  const [faces, sides] = slab.groups;
  const edge = slab.clone();
  slab.setDrawRange(faces.start, faces.count);
  edge.setDrawRange(sides.start, sides.count);
  k.mesh(table, k.mat("glass", "#e0f0ef"), slab, [0, .743, 0]);
  k.mesh(table, k.mat("ceramic", "#244541"), edge, [0, .743, 0]);
  return table;
}

// P62131X2 Alexa. Shape the cloth over four diagonal seams and sink the
// crossings further into the foam. The back narrows as it reclines.
function upholstery(back) {
  const height = back ? .51 : .48;
  const depth = back ? .064 : .084;
  const radius = back ? .022 : .035;
  const geo = new T.BoxGeometry(.47, height, depth, 56, 60, 4);
  const p = geo.attributes.position;
  const core = new T.Vector3(.235, height / 2, depth / 2).subScalar(radius);
  const min = core.clone().negate();
  const colors = new T.BufferAttribute(new Float32Array(p.count * 3), 3);
  const point = new T.Vector3();
  const origin = new T.Vector3();
  for (let i = 0; i < p.count; i++) {
    point.fromBufferAttribute(p, i);
    origin.copy(point).clamp(min, core);
    point.sub(origin).normalize().multiplyScalar(radius).add(origin);
    const v = point.y / height + .5;
    const x = point.x * (back ? .94 - .19 * v : 1 - .06 * v);
    const y = point.y - (back ? .015 : 0);
    const d1 = Math.abs(Math.abs(y + 1.5 * x) - .129);
    const d2 = Math.abs(Math.abs(y - 1.5 * x) - .129);
    const seam = Math.exp(-((Math.min(d1, d2) / .012) ** 2));
    const tuft = Math.exp(-(d1 * d1 + d2 * d2) / .002);
    const face = T.MathUtils.smoothstep(point.z, 0, depth / 2);
    const puff = (1 - (point.x / .235) ** 2) * (1 - (2 * point.y / height) ** 2);
    const z = point.z + face * (.012 * puff - .006 * seam - .012 * tuft);
    const shade = 1 - face * (.29 * seam + .15 * tuft);
    colors.setXYZ(i, shade, shade, shade);
    if (back) p.setXYZ(i, x, .4 + height * v, -.182 - .086 * v + .45 * x * x + z);
    else p.setXYZ(i, x, .442 + z, .3 - height * v);
  }
  geo.setAttribute("color", colors);
  geo.computeVertexNormals();
  return geo;
}

export function accent(k) {
  const chair = k.group();
  const silver = k.mat("chrome", "#eff0f0");
  const cloth = k.mat("fabric", "#d0cdcc").clone();
  cloth.vertexColors = true;
  for (const back of [false, true]) {
    k.mesh(chair, cloth, upholstery(back), [0, 0, 0]);
    const leg = new T.BoxGeometry(.04, .38, .04);
    const p = leg.attributes.position;
    for (let i = 0; i < p.count; i++) {
      if (p.getY(i) < 0) p.setXYZ(i, p.getX(i) * .55, -.19, p.getZ(i) * .55 - (back ? .07 : 0));
    }
    leg.computeVertexNormals();
    for (const sign of [-1, 1]) {
      const x = sign * (back ? .192 : .207);
      const z = back ? -.167 : .266;
      k.mesh(chair, silver, leg, [x, .195, z]);
      k.box(chair, k.mat("matte", "#292625"), [.022, .005, .022], [x, .0025, z - (back ? .07 : 0)]);
    }
  }
  k.box(chair, silver, [.454, .018, .493], [0, .392, .039], .005);
  for (const [x, y] of [[0, .799], [-.086, .67], [.086, .67], [0, .541]]) {
    const z = -.182 - .086 * (y - .4) / .51 + .45 * x * x + .028;
    k.ball(chair, k.mat("fabric", "#bcb9b8"), [.026, .026, .017], [x, y, z]);
  }
  return chair;
}
