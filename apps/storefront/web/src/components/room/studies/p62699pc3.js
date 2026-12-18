import * as T from "three";
import { finishChair, shaded, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";

// P62699PC3 Hayden, 150 cm × 76 cm. Blade spacing and rebates estimated from photos.
export function main(k) {
  const g = k.group();
  const rim = k.mat("metal", "#212126");
  const plate = k.mat("metal", "#393939");
  // The rolled lower lip tucks back before the stepped metal carrier.
  const polish = k.mat("chrome", "#4d4b49");
  k.cylinder(g, rim, .75, .748, .032, [0, .719, 0], 128);
  k.cylinder(g, polish, .748, .75, .003, [0, .7365, 0], 128);
  k.cylinder(g, plate, .742, .741, .002, [0, .739, 0], 128);
  k.cylinder(g, polish, .748, .743, .005, [0, .7005, 0], 128);
  k.cylinder(g, rim, .736, .728, .006, [0, .696, 0], 128);
  for (let i = 0; i < 4; i++) {
    const wing = k.group(g);
    wing.rotation.y = Math.PI * i / 2;
    // Keep a narrow shadow line at the foot of the panel and a clean
    // meeting at the hub instead of four overlapping bottom faces.
    k.box(wing, rim, [.041, .691, .418], [0, .348, .251], .002);
    k.box(wing, rim, [.045, .003, .398], [0, .0015, .25], .001);
    k.box(wing, polish, [.061, .011, .422], [0, .6875, .253], .0015);
    k.box(wing, polish, [.045, .675, .006], [0, .344, .46], .001);
    for (const side of [-1, 1]) {
      k.box(wing, plate, [.009, .689, .422], [.024 * side, .348, .253], .0015);
    }
  }
  k.cylinder(g, plate, .055, .055, .694, [0, .347, 0]);

  finishChair(k, g);
  // Roll the stone surface over the edge with a continuous planar UV projection.
  const profile = [[0, .74], [.739, .74], [.742, .741], [.743, .743], [.743, .757], [.742, .759]];
  for (let i = 34; i >= 0; i--) profile.push([.74 * i / 34, .76]);
  const top = new T.LatheGeometry(profile.map(p => new T.Vector2(...p)), 128);
  const { position, uv } = top.attributes;
  const colors = [];
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), z = position.getZ(i);
    uv.setXY(i, .5 + .52 * z + .3 * x, .5 + .3 * z - .52 * x + position.getY(i) - .76);
    // Honey-coloured mineral bands running across the cooler marble pattern.
    const warp = .024 * Math.sin(14 * x + 7 * z) + .011 * Math.cos(51 * x - 34 * z);
    const vein = Math.min(Math.abs(z + .18 * x - .165 + warp), Math.abs(x + .3 * z - .22 + warp));
    const tint = Math.exp(-vein * 45) * (.75 + .25 * Math.sin(34 * x));
    const shade = .71 + .29 * T.MathUtils.smoothstep(position.getY(i), .741, .759);
    colors.push(shade * (1 - .24 * tint), shade * (1 - .4 * tint), shade * (1 - .61 * tint));
  }
  top.setAttribute("color", new T.Float32BufferAttribute(colors, 3));
  const stone = k.mat("marble", "#fffef9").clone();
  stone.vertexColors = true;
  k.mesh(g, stone, smoothNormals(top));
  return g;
}

// The back inclines farther than the arms. Both upholstery layers converge
// at the same rolled edge, with rounded ends and a single continuous welt.
function shell(u, v, side) {
  const a = u * Math.PI / 2, t = v * Math.PI;
  const x = Math.sin(a), h = (1 - Math.cos(t)) / 2;
  const dart = side < 0 ? Math.exp(-(((Math.abs(u) - .25) / .04) ** 2)) : 0;
  const loft = side * (.026 + .006 * Math.sin(t) - .005 * dart) *
    Math.sqrt((1 - x ** 20) * (1 - (2 * h - 1) ** 14));
  const crest = .568 + .279 * (1 - x * x) ** 2;
  return [
    .226 * Math.sin(a + .28 * x * (1 - x * x)) + x * loft,
    .4 + (crest - .4) * h,
    -.166 + .338 * x * x - .08 * x ** 8 * (1 - Math.sin(t))
      - .069 * (1 - x * x) * h - loft * Math.cos(a),
  ];
}

function upholstery(k, g, material, side, from, to, segments) {
  const vertices = [], indices = [], uv = [];
  for (let i = 0; i <= segments; i++) {
    const u = from + (to - from) * i / segments;
    for (let j = 0; j <= 24; j++) {
      const p = shell(u, j / 24, side);
      vertices.push(...p);
      uv.push(u * .47, p[1]);
      if (!i || !j) continue;
      const d = vertices.length / 3 - 1, b = d - 25;
      if (side > 0) indices.push(b - 1, b, d, b - 1, d, d - 1);
      else indices.push(b - 1, d, b, b - 1, d - 1, d);
    }
  }
  const geo = new T.BufferGeometry();
  geo.setAttribute("position", new T.Float32BufferAttribute(vertices, 3));
  geo.setAttribute("uv", new T.Float32BufferAttribute(uv, 2));
  geo.setIndex(indices);
  geo.computeVertexNormals();
  shaded(k, g, material, geo, (p, i) => {
    const v = (i % 25) / 24;
    return 1 - (side < 0 ? .32 : .22) * (1 - T.MathUtils.smoothstep(p.y, .408, .514))
      - .18 * T.MathUtils.smoothstep(v, .84, 1);
  });
}

// P62662 Winona. One chair for the radial arrangement.
export function accent(k) {
  const g = k.group();
  const gold = k.mat("brass", "#e7bb64"), cream = k.mat("leather", "#fff1de");
  const taupe = k.mat("leather", "#c5b39f"), thread = k.mat("leather", "#deccb6");
  upholstery(k, g, k.mat("linen", "#e1cdb3"), 1, -1, 1, 64);
  upholstery(k, g, k.mat("linen", "#f7e6cc"), -1, -.25, .25, 16);
  const edge = [];
  for (const s of [-1, 1]) {
    upholstery(k, g, cream, -1, s < 0 ? -1 : .25, s < 0 ? -.25 : 1, 24);
    k.pipe(g, thread, Array.from({ length: 13 }, (_, i) => shell(.25 * s, i / 12, -1)), .0012);
    topstitch(k, g, thread, Array.from({ length: 25 }, (_, i) => shell(.261 * s, i / 24, -1)), .00051);
    for (let i = 0; i < 24; i++) edge.push(shell(s * (i / 12 - 1), (s + 1) / 2, 0));
    for (let i = 0; i < 12; i++) edge.push(shell(s, .5 + s * (.5 - i / 12), 0));

    const strap = new T.Shape();
    strap.moveTo(-.036, 0).lineTo(.036, 0).lineTo(.018, .148);
    strap.absarc(0, .148, .018, 0, Math.PI).closePath();
    const tab = new T.ExtrudeGeometry(strap, { depth: .003, bevelThickness: .001, bevelSize: .001, bevelSegments: 3, curveSegments: 10 });
    const mount = k.mesh(g, gold, tab, [s * .225, .335, .065]);
    mount.rotation.set(0, s * Math.PI / 2, -s * .145, "ZYX");
    k.box(g, gold, [.034, .005, .07], [s * .211, .334, .065], .0016);
    k.rod(g, gold, [s * .224, .482, .065], [s * .257, .482, .065], .016, 32);
    k.rod(g, gold, [s * .256, .482, .065], [s * .26, .482, .065], .012, 28);
    k.rod(g, gold, [s * .259, .482, .065], [s * .261, .482, .065], .007, 20);
    const hem = Array.from({ length: 33 }, (_, i) => shell(s * i / 32, .947, 1));
    topstitch(k, g, taupe, hem, .0007);
    for (const z of [-1, 1]) {
      const leg = k.group(g);
      leg.position.set(s * .195, .0035, z * .194 + .03);
      leg.rotation.set(z < 0 ? .208 : -.133, 0, s * .105);
      k.cylinder(leg, taupe, .022, .013, .29, [0, .211, 0], 24);
      k.cylinder(leg, gold, .0133, .011, .065, [0, .0345, 0], 24);
      k.cylinder(leg, gold, .014, .014, .005, [0, .068, 0], 16);
      // The posts splay in both axes but the glides sit flat on the floor.
      k.cylinder(g, k.mat("matte", "#302d29"), .01, .009, .007, [leg.position.x, .0035, leg.position.z], 16);
    }
  }
  k.pipe(g, thread, edge, .003, true);

  // The seat has a broad, nearly flat front and a narrower elliptical rear.
  const profile = [[0, .334], [.96, .334], [.991, .337], [1, .343], [1, .356],
    [.993, .359], [1.01, .362], [1, .365], [.997, .38], [.974, .397],
    [.916, .412], [.78, .423], [.56, .431], [.3, .435], [0, .436]];
  const seat = new T.LatheGeometry(profile.map(p => new T.Vector2(...p)), 80);
  const { position, uv } = seat.attributes;
  const piping = [];
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), z = position.getZ(i);
    const r = Math.hypot(x, z);
    const scale = z > 0 ? r / (x ** 6 + z ** 6) ** (1 / 6) : 1;
    const y = position.getY(i);
    const px = .226 * scale * x, pz = .035 + .218 * scale * z;
    position.setXYZ(i, px, y, pz);
    uv.setXY(i, px, pz - .35 * (y - .38));
    if (i % profile.length === 6 && i < 80 * profile.length) piping.push([px, y, pz]);
  }
  k.pipe(g, thread, piping, .00165, true);
  shaded(k, g, cream, smoothNormals(seat), p =>
    1 - .22 * T.MathUtils.smoothstep(-p.z, .04, .18) - .16 * (1 - T.MathUtils.smoothstep(p.y, .34, .397)));
  return finishChair(k, g);
}
