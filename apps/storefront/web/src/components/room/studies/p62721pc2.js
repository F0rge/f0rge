import * as T from "three";
import { finishChair, shaded, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";

function profile(shape, depth, bevel) {
  return new T.ExtrudeGeometry(shape, {
    depth, bevelThickness: bevel, bevelSize: bevel, bevelSegments: 3, curveSegments: 10,
  });
}

// P62721PC2 Cassia. The underside slopes in sharply below a slim lip.
function tabletop() {
  const shape = new T.Shape();
  const x = 1.468, y = .493, r = .012;
  shape.moveTo(-x + r, -y);
  shape.lineTo(x - r, -y).quadraticCurveTo(x, -y, x, -y + r);
  shape.lineTo(x, y - r).quadraticCurveTo(x, y, x - r, y);
  shape.lineTo(-x + r, y).quadraticCurveTo(-x, y, -x, y - r);
  shape.lineTo(-x, -y + r).quadraticCurveTo(-x, -y, -x + r, -y);
  const slab = new T.ExtrudeGeometry(shape, {
    depth: .008, bevelSize: .032, bevelThickness: .034, bevelSegments: 1,
  });
  const { position, uv } = slab.attributes;
  const colors = [];
  for (let i = 0; i < position.count; i++) {
    // Compress only the upper bevel to a two-millimetre edge break.
    if (position.getZ(i) > .009) {
      position.setXYZ(i, position.getX(i) * 1.498/x, position.getY(i) * .523/y, .01);
    }
    // Run the veneer along the length of the slab. The bevel follows
    // the same board instead of restarting the print at the edge.
    uv.setXY(i, position.getX(i) + .18, position.getY(i) + position.getZ(i) * .27);
    // The end grain and the board's edge are lighter than the stained face.
    const edge = position.getZ(i) < .009 ? 1.48 : 1;
    colors.push(edge, edge, edge);
  }
  slab.setAttribute("color", new T.Float32BufferAttribute(colors, 3));
  slab.computeVertexNormals();
  return slab.rotateX(-Math.PI/2);
}

export function main(k) {
  const table = k.group();
  const gold = k.mat("brass", "#d4a465");
  const veneer = k.mat("wood", "#403538").clone();
  veneer.vertexColors = true;
  k.mesh(table, veneer, tabletop(), [0, .74, 0]);

  // A folded strap continues along the floor to meet each open trestle.
  const strap = new T.Shape();
  strap.moveTo(.464, .707).lineTo(.464, .022);
  strap.quadraticCurveTo(.464, .003, .483, .003).lineTo(.83, .003);
  strap.lineTo(.83, .013).lineTo(.483, .013);
  strap.quadraticCurveTo(.474, .013, .474, .022).lineTo(.474, .707);
  const fold = profile(strap, .032, .0008);
  const polish = k.mat("chrome", "#e6b874");
  for (const side of [-1, 1]) {
    const base = k.group(table);
    if (side < 0) base.rotation.y = Math.PI;
    k.mesh(base, gold, fold, [0, 0, -.016]);
    // A slim return just below the board ties the end trestle to the flutes.
    k.box(base, gold, [.063, .013, .682], [.86, .7005, 0], .0016);
    k.box(base, gold, [.367, .011, .033], [.647, .7005, 0], .0012);
    for (const x of [.517, .565, .613]) {
      k.box(base, gold, [.012, .684, .024], [x, .354, 0], .0018);
    }
    k.box(base, gold, [.063, .012, .682], [.86, .008, 0], .002);
    for (const z of [-.322, .322]) {
      k.box(base, gold, [.063, .683, .038], [.86, .354, z], .003);
      for (const y of [.022, .686]) {
        k.box(base, polish, [.065, .016, .04], [.86, y, z], .001);
      }
      k.box(base, gold, [.11, .006, .087], [.86, .705, z], .0015);
      k.box(base, k.mat("matte", "#302522"), [.054, .003, .032], [.86, .0015, z], .001);
    }
  }
  return finishChair(k, table);
}

// P62696 Minelli. A superellipse keeps the cushions broad and gently crowned.
function round(v, power) {
  return Math.sign(v) * Math.pow(Math.abs(v), power);
}

function pad(back, angle, h) {
  const radius = Math.pow(Math.max(0, 1 - h*h), .35);
  const x = radius * round(Math.cos(angle), .54);
  const v = radius * round(Math.sin(angle), .54);
  // The filling compresses slightly where the cover turns under the cord.
  const pinch = 1 - .018 * Math.exp(-((h / .09) ** 2));
  if (back) {
    // Tuck the rear face inside the bow of the timber rail.
    return [.233*x*pinch, .115*v*pinch, -.053*round(h, .85) + .061*x*x - .015*v];
  }
  const crown = .009 * (1 - x * x) * (1 - v * v);
  return [.256*x*pinch, (.051 + crown)*round(h, .91) + .011*x*x, .249*v*pinch];
}

export function accent(k) {
  const chair = k.group();
  const ebony = k.mat("wood", "#29272a");
  const cream = k.mat("fabric", "#fff2dd");
  const gold = k.mat("brass", "#e0b56d");
  const trim = k.mat("fabric", "#cdbda8");
  for (const back of [false, true]) {
    const geo = new T.SphereGeometry(1, 64, 32);
    const { position, uv } = geo.attributes;
    for (let i = 0; i < position.count; i++) {
      const h = position.getY(i);
      const angle = Math.atan2(position.getZ(i), position.getX(i));
      const [x, y, z] = pad(back, angle, h);
      position.setXYZ(i, x, y, z);
      uv.setXY(i, x, back ? y : z);
    }
    const at = back ? [0, .673, -.203] : [0, .42, .021];
    const cover = shaded(k, chair, cream, smoothNormals(geo), p =>
      .985 - .27 * (1 - T.MathUtils.smoothstep(p.y, back ? -.115 : -.043, 0))
        - (back ? 0 : .19 * T.MathUtils.smoothstep(-p.z, .105, .244)), at);
    const loop = h => Array.from({ length: 64 }, (_, i) => pad(back, i * Math.PI / 32, h));
    k.pipe(cover, trim, loop(0), .0021, true);
    topstitch(k, cover, trim, loop(back ? -.098 : .098), .00065, true);
  }

  const wrap = new T.Shape();
  wrap.moveTo(-.288, .075).bezierCurveTo(-.288, .212, -.23, .257, 0, .257);
  wrap.bezierCurveTo(.23, .257, .288, .212, .288, .075).lineTo(.266, .075);
  wrap.bezierCurveTo(.266, .195, .21, .235, 0, .235);
  wrap.bezierCurveTo(-.21, .235, -.266, .195, -.266, .075);
  const bow = profile(wrap, .057, .002).rotateX(-Math.PI/2);
  k.mesh(chair, ebony, smoothNormals(bow), [0, .587, 0]);

  const leg = new T.Shape();
  leg.moveTo(-.184, .002).lineTo(-.184, .612);
  leg.quadraticCurveTo(-.184, .644, -.152, .644).lineTo(.074, .644);
  leg.lineTo(.074, .587).lineTo(-.112, .587);
  leg.quadraticCurveTo(-.123, .587, -.123, .576).lineTo(-.123, .002);
  const arm = smoothNormals(profile(leg, .022, .002).rotateY(Math.PI/2));
  // Follow the long grain up the front post, then along the arm return.
  const { position, uv } = arm.attributes;
  for (let i = 0; i < position.count; i++) {
    const z = position.getZ(i), y = position.getY(i), x = position.getX(i);
    const bend = T.MathUtils.smoothstep(y, .571, .612);
    uv.setXY(i, y - bend * (z - .15), x + (1 - bend) * (z - .15) + bend * (y - .613));
  }
  for (const sign of [-1, 1]) {
    k.mesh(chair, ebony, arm, [.277*sign - .011, 0, 0]);
    k.box(chair, ebony, [.059, .595, .027], [.038*sign, .2975, -.245], .005);
    k.box(chair, ebony, [.03, .048, .36], [.229*sign, .365, -.017], .004);
  }
  k.box(chair, ebony, [.542, .052, .039], [0, .364, .152], .004);
  k.box(chair, ebony, [.455, .048, .055], [0, .365, -.207], .006);
  for (const z of [-.094, .061]) {
    k.box(chair, ebony, [.434, .015, .062], [0, .365, z], .002);
  }
  for (const y of [.105, .488]) {
    for (const face of [-1, 1]) {
      k.box(chair, gold, [.07, .028, .004], [0, y, -.245 + face*.015], .001);
      for (const x of [-.025, .025]) {
        k.rod(chair, gold, [x, y, -.245 + face*.016], [x, y, -.245 + face*.018], .0035, 12);
      }
    }
  }
  return finishChair(k, chair);
}
