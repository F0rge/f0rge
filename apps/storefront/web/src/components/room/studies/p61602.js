import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";
import { finishChair, glassTop, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";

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
    depth: .736, bevelThickness: .002, bevelSize: .002, bevelSegments: 3, curveSegments: 30,
  });
  // Weld the extruded strip for an uninterrupted reflection across each bend.
  solid.deleteAttribute("uv");
  solid.deleteAttribute("normal");
  const shell = mergeVertices(solid);
  shell.computeVertexNormals();
  return { shell: shell.rotateX(-Math.PI / 2), shape };
}

export function main(k) {
  const table = k.group();
  const gold = k.mat("chrome", "#f7cd79");
  const { shell, shape } = pedestal();
  const foot = k.mat("matte", "#51422d");
  const base = k.group();
  const inset = new T.ExtrudeGeometry(shape, { depth: .007, bevelEnabled: false, curveSegments: 16 })
    .rotateX(-Math.PI / 2).scale(.97, 1, .97);
  k.mesh(base, foot, inset);
  k.mesh(base, gold, shell.scale(1, .728 / .74, 1), [0, .008, 0]);
  // The stepped cap leaves a fine recess under the polished top rim.
  const cap = new T.ExtrudeGeometry(shape, {
    depth: .006, bevelThickness: .0015, bevelSize: .0015, bevelSegments: 2, curveSegments: 24,
  }).rotateX(-Math.PI / 2);
  k.mesh(base, k.mat("brass", "#deb466"), cap, [0, .7355, 0]);
  for (const x of [-.61, .61]) {
    const copy = base.clone();
    copy.position.set(x, 0, .07);
    table.add(copy);
  }
  glassTop(k, table, k.mat("glass", "#e0f0ef"), 2.6, 1.2, .76, .017, .05);
  return table;
}

// P62131X2 Alexa. Shape the cloth over four diagonal seams and sink the
// crossings further into the foam. The back narrows as it reclines.
function upholstery(back) {
  const height = back ? .51 : .48;
  const depth = back ? .064 : .084;
  const radius = back ? .022 : .035;
  const geo = new T.BoxGeometry(.47, height, depth, 50, 56, 6);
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
    const seam = Math.exp(-((Math.min(d1, d2) / .021) ** 2));
    const tuft = Math.exp(-(d1 * d1 + d2 * d2) / .002);
    const face = T.MathUtils.smoothstep(point.z, 0, depth / 2);
    const puff = (1 - (point.x / .235) ** 2) * (1 - (2 * point.y / height) ** 2);
    // Upholstery pulls towards the four tuft crossings and rounds over
    // the back board. Leave the borders full enough to carry the piping.
    const inset = T.MathUtils.smoothstep(puff, 0, .16);
    const pull = .0016 * Math.sin(150 * (x + y)) * tuft;
    const z = point.z + face * (.016 * puff - (.008 * seam + .014 * tuft + pull) * inset)
      - (back ? .004 * (1 - face) * puff : 0);
    const shade = 1 - face * (.18 * seam + .24 * tuft) * inset
      - .22 * (back ? (1 - T.MathUtils.smoothstep(v, .09, .26)) : v ** 6);
    const n = geo.attributes.normal;
    geo.attributes.uv.setXY(i, n.getX(i) ? point.z : x, n.getY(i) ? point.z : point.y);
    colors.setXYZ(i, shade, shade, shade);
    if (back) p.setXYZ(i, x, .4 + height * v, -.182 - .086 * v + .45 * x * x + z);
    else p.setXYZ(i, x, .442 + z, .3 - height * v);
  }
  geo.setAttribute("color", colors);
  return smoothNormals(geo);
}

export function accent(k) {
  const chair = k.group();
  const silver = k.mat("chrome", "#eff0f0");
  const cloth = k.mat("fabric", "#d0cdcc").clone();
  cloth.vertexColors = true;
  for (const back of [false, true]) {
    k.mesh(chair, cloth, upholstery(back), [0, 0, 0]);
    const leg = new RoundedBoxGeometry(.04, .38, .04, 2, .0021);
    const p = leg.attributes.position;
    for (let i = 0; i < p.count; i++) {
      const t = .5 - p.getY(i) / .38;
      const taper = 1 - t * .45;
      p.setXYZ(i, p.getX(i) * taper, p.getY(i), p.getZ(i) * taper - (back ? .07 * t : 0));
    }
    smoothNormals(leg);
    for (const sign of [-1, 1]) {
      const x = sign * (back ? .192 : .207);
      const z = back ? -.167 : .266;
      k.mesh(chair, silver, leg, [x, .195, z]);
      k.box(chair, k.mat("matte", "#292625"), [.022, .005, .022], [x, .0025, z - (back ? .07 : 0)]);
      k.box(chair, silver, [.043, .013, .043], [x, .379, z], .001);
    }
  }
  k.box(chair, silver, [.454, .018, .493], [0, .392, .039], .005);
  // Follow the actual taper, rounded corners and rake of the back panel.
  const welt = k.mat("fabric", "#aba7a4");
  const rim = [];
  for (let i = 0; i < 4; i++) {
    const sx = i === 0 || i === 3 ? 1 : -1;
    const sy = i < 2 ? 1 : -1;
    const add = (u, y) => {
      const v = y / .51 + .5;
      const x = u * (.94 - .19 * v);
      rim.push([x, .4 + .51 * v, -.182 - .086 * v + .45 * x * x - .01]);
    };
    for (let j = 0; j <= 5; j++) {
      const a = (i + j / 5) * Math.PI / 2;
      add(.213 * sx + .022 * Math.cos(a), .233 * sy + .022 * Math.sin(a));
    }
    for (let j = 1; j < 12; j++) {
      const t = 1 - j / 6;
      if (i % 2) add(sx * .235, sy * .233 * t);
      else add(sx * .213 * t, sy * .255);
    }
  }
  k.pipe(chair, welt, rim, .0019, true);
  // A second cord follows the seat boxing, including its taper at the back.
  const lip = [];
  for (let i = 0; i < 4; i++) {
    for (let j = 0; j <= 7; j++) {
      const a = (i + j / 7) * Math.PI / 2;
      const x = (i === 0 || i === 3 ? .2 : -.2) + .035 * Math.cos(a);
      const z = (i < 2 ? .205 : -.205) + .035 * Math.sin(a);
      lip.push([x * (.97 + .06 * z / .48), .446, .06 + z]);
    }
  }
  k.pipe(chair, welt, lip, .0019, true);
  topstitch(k, chair, welt, lip.map(([x, y, z]) => [x, y - .006, z]), .00064, true);
  const button = new T.SphereGeometry(1, 16, 10).scale(.012, .012, .007);
  const uv = button.attributes.uv;
  for (let i = 0; i < uv.count; i++) uv.setXY(i, .075 * uv.getX(i), .038 * uv.getY(i));
  for (const [x, y] of [[0, .799], [-.086, .67], [.086, .67], [0, .541]]) {
    const z = -.182 - .086 * (y - .4) / .51 + .45 * x * x + .028;
    k.mesh(chair, k.mat("fabric", "#bcb9b8"), button, [x, y, z]);
  }
  return finishChair(k, chair);
}
