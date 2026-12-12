import * as T from "three";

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
  for (let i = 0; i < position.count; i++) {
    // Compress only the upper bevel to a two-millimetre edge break.
    if (position.getZ(i) > .009) {
      position.setXYZ(i, position.getX(i) * 1.498/x, position.getY(i) * .523/y, .01);
    }
    uv.setX(i, uv.getX(i)/3);
  }
  slab.computeVertexNormals();
  return slab.rotateX(-Math.PI/2);
}

export function main(k) {
  const table = k.group();
  const gold = k.mat("brass", "#d4a465");
  k.mesh(table, k.mat("wood", "#372f32"), tabletop(), [0, .74, 0]);

  // A folded strap continues along the floor to meet each open trestle.
  const strap = new T.Shape();
  strap.moveTo(.464, .707).lineTo(.464, .022);
  strap.quadraticCurveTo(.464, .003, .483, .003).lineTo(.83, .003);
  strap.lineTo(.83, .013).lineTo(.483, .013);
  strap.quadraticCurveTo(.474, .013, .474, .022).lineTo(.474, .707);
  const fold = profile(strap, .032, .0008);
  for (const side of [-1, 1]) {
    const base = k.group(table);
    if (side < 0) base.rotation.y = Math.PI;
    k.mesh(base, gold, fold, [0, 0, -.016]);
    for (const x of [.517, .565, .613]) {
      k.box(base, gold, [.012, .695, .024], [x, .36, 0], .001);
    }
    k.box(base, gold, [.063, .012, .682], [.86, .008, 0], .002);
    for (const z of [-.322, .322]) {
      k.box(base, gold, [.063, .696, .038], [.86, .36, z], .003);
      k.box(base, k.mat("matte", "#302522"), [.054, .003, .032], [.86, .0015, z], .001);
    }
  }
  return table;
}

// P62696 Minelli. A superellipse keeps the cushions broad and gently crowned.
function round(v, power) {
  return Math.sign(v) * Math.pow(Math.abs(v), power);
}

function cushion(back) {
  const geo = new T.SphereGeometry(1, 64, 32);
  const p = geo.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const h = p.getY(i);
    const angle = Math.atan2(p.getZ(i), p.getX(i));
    const radius = Math.pow(Math.max(0, 1 - h*h), .35);
    const x = radius * round(Math.cos(angle), .54);
    const v = radius * round(Math.sin(angle), .54);
    if (back) {
      p.setXYZ(i, .233*x, .115*v, -.058*round(h, .85) + .061*x*x - .016*v);
    } else {
      p.setXYZ(i, .256*x, .051*round(h, .91) + .011*x*x, .249*v);
    }
  }
  geo.computeVertexNormals();
  return geo;
}

export function accent(k) {
  const chair = k.group();
  const ebony = k.mat("wood", "#1e1d20");
  const cream = k.mat("fabric", "#fff2dd");
  const gold = k.mat("brass", "#e0b56d");
  k.mesh(chair, cream, cushion(false), [0, .42, .021]);
  k.mesh(chair, cream, cushion(true), [0, .673, -.2074]);
  const seam = Array.from({length: 48}, (_, i) => {
    const a = i * Math.PI/24;
    const x = round(Math.cos(a), .54), v = round(Math.sin(a), .54);
    return [.233*x, .673 + .115*v, -.2074 + .061*x*x - .016*v];
  });
  k.pipe(chair, k.mat("fabric", "#efdfc7"), seam, .0021, true);

  const wrap = new T.Shape();
  wrap.moveTo(-.288, .075).bezierCurveTo(-.288, .212, -.23, .257, 0, .257);
  wrap.bezierCurveTo(.23, .257, .288, .212, .288, .075).lineTo(.266, .075);
  wrap.bezierCurveTo(.266, .195, .21, .235, 0, .235);
  wrap.bezierCurveTo(-.21, .235, -.266, .195, -.266, .075);
  k.mesh(chair, ebony, profile(wrap, .057, .002).rotateX(-Math.PI/2), [0, .587, 0]);

  const leg = new T.Shape();
  leg.moveTo(-.184, .002).lineTo(-.184, .612);
  leg.quadraticCurveTo(-.184, .644, -.152, .644).lineTo(.074, .644);
  leg.lineTo(.074, .587).lineTo(-.112, .587);
  leg.quadraticCurveTo(-.123, .587, -.123, .576).lineTo(-.123, .002);
  const arm = profile(leg, .022, .002).rotateY(Math.PI/2);
  for (const sign of [-1, 1]) {
    k.mesh(chair, ebony, arm, [.277*sign - .011, 0, 0]);
    k.box(chair, ebony, [.059, .595, .027], [.038*sign, .2975, -.245], .005);
    k.box(chair, ebony, [.03, .048, .36], [.229*sign, .365, -.017], .004);
  }
  k.box(chair, ebony, [.542, .052, .039], [0, .364, .152], .004);
  k.box(chair, ebony, [.455, .048, .055], [0, .365, -.207], .006);
  for (const y of [.105, .488]) {
    for (const face of [-1, 1]) {
      k.box(chair, gold, [.07, .028, .004], [0, y, -.245 + face*.015], .001);
    }
  }
  return chair;
}
