import * as T from "three";
import { random } from "../viewer/materials.js";
import { bedding, cloth, pad, sham, tailor } from "./bedroom.js";

// Offset the bevel inward so the upholstery rolls back into each stitched joint.
function panel(outline, depth, bevel, gap = 0, roll = bevel) {
  return new T.ExtrudeGeometry(new T.Shape(outline), {
    depth: depth - 2 * bevel,
    bevelOffset: -roll - gap,
    bevelSize: roll,
    bevelThickness: bevel,
    bevelSegments: 5,
  }).translate(0, 0, bevel);
}

// Each fan seam is shared by the two adjoining pads. Turn the outer three
// seams through a smooth elbow before they run horizontally to the edge.
function headboard(k, g, velvet, backing) {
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
  k.box(g, backing, [3.177, 1.786, .113], [0, .926, -1.0635], .016);
  function fan(points, mirror) {
    // Stretch the front bevel wide so the velvet curves gently into each seam.
    // The compressed nap in the grooves stays dark from either side of the bed.
    const geo = tailor(panel(points, .048, .022, .0007, .034), (p, uv, i) => {
      const lift = Math.max(0, (p.z - .026) / .022);
      uv.setXY(i, p.x, p.y);
      return .29 + .71 * lift ** 2;
    });
    k.mesh(g, velvet, geo, [0, 0, -1.011]);
    if (mirror) k.mesh(g, velvet, geo, [0, 0, -1.011]).scale.x = -1;
  }
  fan([...lines[0], ...ray(-.052, -.168).reverse()], false);
  for (let i = 0; i < lines.length - 1; i++) {
    const corner = i === 1 ? [new T.Vector2(edge, top)] : [];
    fan([...lines[i], ...corner, ...lines[i + 1].slice().reverse()], true);
  }
}

// A repeating weave on the piped middle pair. Mipmaps soften the diamonds at room scale.
function jacquard(k) {
  const fabric = cloth(k, "fabric", "#f7ede2");
  const tile = new Uint8Array(32 * 32 * 4);
  for (let i = 0; i < 32 * 32; i++) {
    const d = Math.abs(i % 32 - 16) + Math.abs((i >> 5) - 16);
    const shade = Math.min(d, 32 - d) < 4 ? 13 : 222 + 20 * Math.cos(d * .8);
    tile.set([shade, shade, shade, 255], i * 4);
  }
  const map = new T.DataTexture(tile, 32, 32);
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.repeat.set(18, 18);
  map.generateMipmaps = true;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.needsUpdate = true;
  fabric.map = map;
  return fabric;
}

// The front pair are cut from different parts of a single variegated pile.
// Keep the fine broken bands in the texture rather than tessellating fibres.
function pile(k) {
  const material = cloth(k, "fabric", "#efe4dc");
  const noise = random(62687);
  const pixels = new Uint8ClampedArray(512 * 256 * 4);
  for (let i = 0; i < pixels.length / 4; i++) {
    const u = i % 512 / 512, v = Math.floor(i / 512) / 256;
    const fuzz = noise() - .5;
    const warp = 1.8 * Math.cos(13 * u + 2 * v) + Math.sin(29 * u - 5 * v);
    const grain = .47 * Math.sin(68 * u + 18 * v) + .18 * Math.sin(108 * v + 77 * u);
    const band = Math.sin(31 * v + warp + grain + .6 * fuzz) + .41 * Math.cos(14 * v + 7 * u);
    const tone = 159 + 68 * Math.tanh(2 * band) + 71 * fuzz;
    pixels[4 * i] = pixels[4 * i + 1] = pixels[4 * i + 2] = tone;
    pixels[4 * i + 3] = 255;
  }
  const map = new T.DataTexture(new Uint8Array(pixels.buffer), 512, 256);
  map.repeat.y = 2;
  map.offset.y = -.5;
  map.generateMipmaps = true;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.needsUpdate = true;
  material.map = map;
  return material;
}

// P62687PC4 Graphite Grey and P62686PC4 Antique Gold. Estimated from king-bed photos.
export function simone(k, finish) {
  const g = k.group();
  const velvet = cloth(k, "velvet", finish);
  const backing = k.mat("velvet", finish);
  const feet = k.mat("wood", "#372e29");
  const linen = cloth(k, "linen", "#fffbf6");
  const patterned = jacquard(k);
  const mink = pile(k);
  headboard(k, g, velvet, backing);
  k.box(g, backing, [1.958, .288, .076], [0, .178, 1.042], .014);
  const channel = pad(.216, .286, .041);
  for (let i = -4; i <= 4; i++) {
    k.mesh(g, velvet, channel, [i * .217, .178, 1.079]);
  }

  // The deck meets the two side rails just beneath the mattress.
  k.box(g, feet, [1.814, .023, 1.97], [0, .235, .021], .002);
  const top = .572;
  bedding(k, g, {
    top, bottom: .246, foot: 1.007, radius: .102, from: .267, to: 1.121,
    throwFabric: cloth(k, "fabric", "#c5b7aa"), rail: .067,
  });
  for (const s of [-1, 1]) {
    k.box(g, feet, [.169, .035, .109], [s * 1.483, .0175, -1.047], .004);
    k.box(g, feet, [.132, .035, .126], [s * .879, .0175, 1.024], .004);
    k.box(g, backing, [.076, .288, 1.988], [s * .943, .178, .019], .016);
    sham(k, g, linen, k.mat("linen", "#e9dfd4"), [.855, .432, .111], [s * .433, top, -.839]);
    sham(k, g, patterned, k.mat("linen", "#392e29"), [.508, .518, .112], [s * .413, top, -.635],
      { tuck: .067 });
    sham(k, g, mink, k.mat("fabric", "#b2a292"), [.428, .399, .103], [s * .299, top, -.44],
      { pile: true, tuck: .022 });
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
    const geometry = panel(plan.getPoints(6), h, Math.min(.0015, h * .25));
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
  const reveal = k.mat("matte", "#130f0d");
  slab(brushed, .46, .363, 0, .043, .032);
  slab(reveal, .45, .353, .043, .003, .03);
  slab(k.mat("wood", "#423936"), .55, .447, .046, .444, .04, "vertical");
  slab(k.mat("marble", "#f4efe9"), .55, .45, .49, .01, .04, "veins");
  k.box(g, reveal, [.467, .39, .003], [0, .268, .2227], .001);
  // Continue the veneer across the drawer fronts. Keep the end grain on the
  // bevels in register with the two broad faces.
  for (const y of [.1715, .3645]) {
    const drawer = panel([[-.23, -.094], [.23, -.094], [.23, .094], [-.23, .094]]
      .map(([x, y]) => new T.Vector2(x, y)), .014, .002, 0, .003);
    const { uv, position } = drawer.attributes;
    for (let i = 0; i < uv.count; i++) {
      uv.setXY(i, position.getX(i) + .5, (position.getY(i) + y) * 1.8);
    }
    k.mesh(g, k.mat("wood", "#4a403e"), drawer, [0, y, .214]);
  }
  return g;
}
