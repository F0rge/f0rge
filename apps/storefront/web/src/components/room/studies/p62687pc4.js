import * as T from "three";

// Offset the bevel inward so the upholstery rolls back into each stitched joint.
function panel(outline, depth, bevel, gap = 0) {
  return new T.ExtrudeGeometry(new T.Shape(outline), {
    depth: depth - 2 * bevel,
    bevelOffset: -bevel - gap,
    bevelSize: bevel,
    bevelThickness: bevel,
    bevelSegments: 5,
  }).translate(0, 0, bevel);
}

// Each fan seam is shared by the two adjoining pads. Turn the outer three
// seams through a smooth elbow before they run horizontally to the edge.
function headboard(k, g, cloth) {
  const edge = 1.59, top = 1.82, base = .032;
  const ray = (x, end) => [new T.Vector2(x, base), new T.Vector2(end, top)];
  function step(x, bend, y) {
    const line = new T.Path();
    line.moveTo(x, base);
    line.lineTo(x, .73);
    line.quadraticCurveTo(x, .82, x + (bend - x) * .075 / (y - .82), .895);
    line.lineTo(bend - (bend - x) * .065 / (y - .82), y - .065);
    line.quadraticCurveTo(bend, y, bend + .075, y);
    line.lineTo(edge, y);
    return line.getPoints(8);
  }
  const lines = [
    ray(.052, .168), ray(.158, .495), step(.422, .697, 1.566),
    step(.676, .902, 1.332), step(.926, 1.112, 1.096),
    [new T.Vector2(edge, base)],
  ];
  k.box(g, cloth, [3.177, 1.786, .113], [0, .926, -1.0635], .016);
  function pad(points, mirror) {
    const geo = panel(points, .048, .012, .0014);
    k.mesh(g, cloth, geo, [0, 0, -1.011]);
    if (mirror) k.mesh(g, cloth, geo, [0, 0, -1.011]).scale.x = -1;
  }
  pad([...lines[0], ...ray(-.052, -.168).reverse()], false);
  for (let i = 0; i < lines.length - 1; i++) {
    const corner = i === 1 ? [new T.Vector2(edge, top)] : [];
    pad([...lines[i], ...corner, ...lines[i + 1].slice().reverse()], true);
  }
}

// A folded throw, with both long ends falling over the side rails.
function coverlet(k, g) {
  const blanket = new T.BoxGeometry(2, 2, 2, 112, 1, 36);
  const p = blanket.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const u = p.getX(i), v = p.getZ(i), t = .012 * p.getY(i);
    const s = Math.abs(u) * 1.246;
    const arc = Math.max(0, (s - .792) / .194);
    const a = Math.min(arc, Math.PI / 2);
    const drop = Math.max(0, arc - a) * .194;
    const travel = Math.max(0, (v - .58) * .635);
    const front = Math.min(travel / .136, Math.PI / 2);
    const hem = Math.max(0, travel - front * .136);
    const ripple = .003 * Math.sin(17 * v + 2 * Math.cos(5 * u) + 4 * u) + .002 * Math.cos(44 * u - 5 * v);
    const radius = .194 + t + ripple * (1 + 8 * drop);
    const x = Math.min(s, .792) + radius * Math.sin(a) + drop * .23;
    const y = .394 + (radius - (.136 + t) * (1 - Math.cos(front)) - hem) * Math.cos(a) - drop;
    const z = .664 + .4 * Math.min(v, .58) + (.136 + t) * Math.sin(front) + .002 * Math.cos(16 * u);
    p.setXYZ(i, Math.sign(u) * x, y, z);
  }
  blanket.computeVertexNormals();
  k.mesh(g, k.mat("fabric", "#c5b7aa"), blanket, [0, 0, 0]);
}

// A repeating weave on the piped middle pair. Mipmaps soften the diamonds at room scale.
function jacquard(k) {
  const fabric = k.mat("fabric", "#e9ded3").clone();
  const tile = new Uint8Array(32 * 32 * 4);
  for (let i = 0; i < 32 * 32; i++) {
    const d = Math.abs(i % 32 - 16) + Math.abs((i >> 5) - 16);
    const shade = Math.min(d, 32 - d) < 5 ? 13 : 222 + 20 * Math.cos(d * .8);
    tile.set([shade, shade, shade, 255], i * 4);
  }
  const map = new T.DataTexture(tile, 32, 32);
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.repeat.set(10, 10);
  map.generateMipmaps = true;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.needsUpdate = true;
  fabric.map = map;
  return fabric;
}

// Pinched corners and a corded perimeter on the square shams.
function sham(k, parent, fabric, cord, w, h, at) {
  const g = k.group(parent);
  g.position.set(...at);
  g.rotation.x = -.16;
  const cushion = new T.BoxGeometry(2, 2, 2, 24, 2, 18);
  const p = cushion.attributes.position;
  function point(u, v, side) {
    const fullness = Math.sqrt(Math.max(0, (1 - u * u) * (1 - v * v)));
    const pinch = v > 0 ? .045 * (1 - Math.abs(u)) * v : 0;
    return [
      w * u * (.46 + .04 * v * v),
      h * v * (.455 + .045 * u * u) - pinch,
      side * (.004 + .11 * fullness) + .006 * Math.sin(12 * u + 6 * v),
    ];
  }
  for (let i = 0; i < p.count; i++) {
    p.setXYZ(i, ...point(p.getX(i), p.getY(i), p.getZ(i)));
  }
  cushion.computeVertexNormals();
  k.mesh(g, fabric, cushion, [0, 0, 0]);
  const rim = [];
  for (let side = 0; side < 4; side++) {
    for (let j = 0; j < 8; j++) {
      const t = j / 4 - 1;
      const [u, v] = [[t, 1], [1, -t], [-t, -1], [-1, t]][side];
      rim.push(point(u, v, 0));
    }
  }
  k.pipe(g, cord, rim, .007, true);
}

// P62687PC4 Graphite Grey and P62686PC4 Antique Gold. Estimated from king-bed photos.
export function simone(k, finish) {
  const g = k.group();
  const cloth = k.mat("velvet", finish);
  const feet = k.mat("wood", "#372e29");
  const linen = k.mat("linen", "#f7f1e8");
  const patterned = jacquard(k);
  headboard(k, g, cloth);
  k.box(g, cloth, [1.958, .288, .076], [0, .178, 1.042], .014);
  for (let i = -4; i <= 4; i++) {
    k.pillow(g, cloth, [.216, .286, .048], [i * .217, .178, 1.095], .012);
  }
  k.box(g, linen, [1.837, .326, 1.984], [0, .409, .024], .117);
  coverlet(k, g);
  for (const s of [-1, 1]) {
    k.box(g, feet, [.169, .035, .109], [s * 1.483, .0175, -1.047], .004);
    k.box(g, feet, [.132, .035, .126], [s * .879, .0175, 1.024], .004);
    k.box(g, cloth, [.076, .288, 1.98], [s * .943, .178, .023], .016);
    sham(k, g, linen, linen, .863, .434, [s * .433, .776, -.838]);
    sham(k, g, patterned, k.mat("linen", "#392e29"), .508, .518, [s * .413, .816, -.635]);
    sham(k, g, k.mat("fabric", "#c0b1a3"), k.mat("fabric", "#d5c6b8"), .428, .399, [s * .299, .758, -.44]);
  }
  return g;
}

export function main(k) {
  return simone(k, "#68615e");
}

// P62695 Alexa. The stone cap follows the same plan radius as the dark cabinet.
export function accent(k) {
  const g = k.group();
  function slab(material, w, d, y, h, radius, grain) {
    const plan = new T.Shape();
    const x = w / 2 - radius, z = d / 2 - radius;
    const quarter = Math.PI / 2;
    [[x, z], [-x, z], [-x, -z], [x, -z]].forEach(([a, b], i) => {
      plan.absarc(a, b, radius, i * quarter, (i + 1) * quarter, false);
    });
    const geometry = panel(plan.getPoints(6), h, .0015);
    // Run the cabinet grain up the curved ends and the pale stone veins across the top.
    const { uv } = geometry.attributes;
    for (let i = 0; i < uv.count; i++) {
      const u = uv.getX(i), v = uv.getY(i);
      if (grain === "vertical") uv.setXY(i, v, 3 * u);
      if (grain === "veins") uv.setXY(i, .37 * u - 1.6 * v, -.56 * u + .5 * v);
    }
    k.mesh(g, material, geometry, [0, y, 0]).rotation.x = -quarter;
  }
  const brushed = k.mat("brass", "#e6d6c4").clone();
  brushed.metalness = .53;
  brushed.roughness = .35;
  slab(brushed, .46, .363, 0, .046, .032);
  slab(k.mat("wood", "#423936"), .55, .447, .046, .444, .04, "vertical");
  slab(k.mat("marble", "#f4efe9"), .55, .45, .49, .01, .04, "veins");
  k.box(g, k.mat("matte", "#130f0d"), [.467, .39, .003], [0, .268, .2227], .001);
  for (const y of [.1715, .3645]) {
    k.box(g, k.mat("wood", "#4a403e"), [.461, .189, .012], [0, y, .219], .0015);
  }
  return g;
}
