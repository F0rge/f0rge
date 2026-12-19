import * as T from "three";
import { groundSize } from "./shading.js";
import { RectAreaLightUniformsLib } from "three/addons/lights/RectAreaLightUniformsLib.js";
import { random, softShadow, surface } from "../viewer/materials.js";
import { binding, bookcase, garden, painting, parquet, plaster, weave } from "./interior-textures.js";

const palettes = {
  linen: { wall: "#ddcbb5", trim: "#e8d8c3", wool: "#d9c8ac", timber: "#694433", accent: "#b57943", floor: "#b7825f" },
  slate: { wall: "#828988", trim: "#a2a19a", wool: "#d6cdbd", timber: "#52372c", accent: "#ac844c", floor: "#946744" },
  moss: { wall: "#a9aa93", trim: "#c5c1a8", wool: "#d3c4ab", timber: "#754e35", accent: "#866342", floor: "#ba9168" },
  clay: { wall: "#d2ae96", trim: "#edd2b5", wool: "#dfc8a9", timber: "#603b2d", accent: "#a34d30", floor: "#ac7453" },
  cocoa: { wall: "#a99180", trim: "#c6b09b", wool: "#dfd3bf", timber: "#553525", accent: "#ad7852", floor: "#bf9169" },
};
// Each setting has its own print, panel count, carpet, border dye and stoneware.
// Window walls hang the print on the opposite wall, visible on orbit.
const collections = {
  P35043PC2: ["fronds", 2, "reed", "#516857", "#b9a489"],
  P35067:    ["arches", 2, "contour", "#514942", "#42372f"],
  P61399:    ["eclipse", 1, "kilim", "#873c25", "#b97250"],
  P61601:    ["grove", 1, "rays", "#826031", "#6f7158"],
  P61602:    ["arches", 3, "steps", "#6e4432", "#e7dccc"],
  P62721PC2: ["fronds", 2, "lattice", "#493929", "#4b4137"],
  P62698PC2: ["coast", 1, "reed", "#344a4b", "#9d7657"],
  P62699PC3: ["coast", 1, "braid", "#753e2d", "#ac6843"],
  P36410PC2: ["fronds", 3, "lattice", "#526143", "#798063"],
  P62687PC4: ["coast", 1, "steps", "#634838", "#b09677"],
  P62686PC4: ["eclipse", 1, "contour", "#84612e", "#475755"],
  P20301PC3: ["grove", 1, "kilim", "#765139", "#95705c"],
  P60867PC2: ["arches", 2, "steps", "#604639", "#884934"],
  P20307PC3: ["grove", 1, "lattice", "#73734d", "#7d8067"],
  P20302PC3: ["fronds", 1, "contour", "#3b5351", "#e2cfaf"],
  P20328:    ["eclipse", 2, "reed", "#59443c", "#8a7563"],
  P20326:    ["coast", 1, "kilim", "#735538", "#644132"],
  P20327:    ["fronds", 2, "reed", "#84482e", "#98583e"],
  P20329:    ["arches", 3, "steps", "#6e603f", "#e8d8ba"],
  P20331PC6: ["grove", 2, "contour", "#3b494c", "#e8dbc1"],
};
const sides = [-1, 1];
const floorY = -.019;
const pi = Math.PI;

function finishes(k, palette, seed, sku) {
  const [print, panels, carpet, dye, glaze] = collections[sku];
  const back = bookcase();
  // Diffuse linen avoids a hard specular cutoff where the folds cross
  // the window emitter. Preserve both the weave and the relief.
  const linen = k.mat("linen", palette.wool);
  const cloth = new T.MeshLambertMaterial({
    color: palette.wool, map: linen.map, normalMap: linen.normalMap, side: T.DoubleSide,
  });
  const sheer = surface("#fff9ee", .96, 0, {
    side: T.DoubleSide, map: cloth.map, emissive: "#fff1d2", transparent: true,
    opacity: .32, depthWrite: false,
  });
  sheer.forceSinglePass = true;
  return {
    palette, cloth, sheer, print, panels, carpet, dye,
    planter: k.mat("ceramic", glaze),
    lamps: [], rand: random(seed),
    outside: new T.MeshBasicMaterial({ map: garden(seed) }),
    wall: surface(palette.wall, .88, 0, { map: plaster() }),
    trim: surface(palette.trim),
    brass: k.mat("brass", "#c69659"),
    bronze: surface("#52382b", .36, .64),
    opal: new T.MeshBasicMaterial({ color: new T.Color(3, 2, 1.15) }),
    oak: k.mat("wood", palette.timber),
    dark: k.mat("wood", "#422c23"),
    stone: k.mat("stone", "#dac9ad"),
    clay: k.mat("ceramic", "#e7dccc"),
    ink: k.mat("matte", "#302922"),
    shelf: surface("#73523f", .84, 0, { map: back, emissive: "#f6bb83", emissiveMap: back }),
  };
}

// A wall and the objects on it cut away together. Submit repeated shapes
// as a single draw per finish, even in the depth pass.
function instances(parent, geometry) {
  const batches = new Map(), pose = new T.Object3D();
  function add(mat, w, h, d, x, y, z) {
    if (!batches.has(mat)) batches.set(mat, []);
    pose.scale.set(w, h, d);
    pose.position.set(x, y, z);
    pose.updateMatrix();
    batches.get(mat).push(pose.matrix.clone());
  }
  function build() {
    for (const [mat, pieces] of batches) {
      const set = new T.InstancedMesh(geometry, mat, pieces.length);
      pieces.forEach((matrix, i) => set.setMatrixAt(i, matrix));
      set.receiveShadow = true;
      parent.add(set);
    }
  }
  return { add, build };
}

function joinery(parent) {
  const { add: box, build } = instances(parent, new T.BoxGeometry());
  function frame(mat, w, h, x, y, z, thickness) {
    for (const sign of sides) {
      box(mat, thickness, h + thickness, thickness, x + sign * w / 2, y, z);
      box(mat, w - thickness, thickness, thickness, x, y + sign * h / 2, z);
    }
  }
  return { box, frame, build };
}

function vessel(bowl, segments) {
  const shape = bowl
    ? [[0, 0], [.35, 0], [.44, .12], [.79, .37], [1, 1], [.94, 1], [.81, .6], [.42, .24], [0, .22]]
    : [[0, 0], [.54, 0], [.87, .14], [1, .41], [.95, .58], [.75, .74], [.39, .82], [.37, 1],
      [.3, 1], [.33, .85], [.4, .75], [0, .73]];
  const profile = new T.SplineCurve(shape.map(([r, y]) => new T.Vector2(r, y)));
  return new T.LatheGeometry(profile.getPoints(segments - 4), segments);
}

function pottery(k, group, mat, x, y, z, radius, height, bowl = false) {
  k.mesh(group, mat, vessel(bowl, 32), [x, y, z]).scale.set(radius, height, radius);
}

function library(group, m, { box }, x, width, height, bays) {
  const vases = instances(group, vessel(false, 20));
  const bowls = instances(group, vessel(true, 20));
  const step = width / bays, rise = (height - .8) / 5;
  const first = Math.floor(m.rand() * 7);
  box(m.dark, width, height, .084, x, height / 2, .042);
  box(m.dark, width, .1, .43, x, .05, .215);
  for (let i = 0; i <= bays; i++) {
    const edge = x - width / 2 + i * step;
    box(m.oak, .058, height, .448, edge, height / 2, .224);
    box(m.brass, .012, height - .21, .012, edge, height / 2, .452);
    if (i === bays) break;
    for (const t of [.25, .75]) {
      box(m.oak, step / 2 - .036, .594, .38, edge + t * step, .4, .24);
      box(m.brass, .103, .013, .028, edge + t * step, .62, .441);
    }
    const mid = edge + step / 2;
    for (let j = 0; j < 5; j++) {
      const y = .76 + j * rise;
      box(m.oak, step - .058, .052, .43, mid, y - .026, .215);
      box(m.shelf, step - .058, rise - .052, .012, mid, y + (rise - .052) / 2, .092);
      box(m.opal, step - .09, .005, .012, mid, y + rise - .056, .352);
      const arrangement = (first + 2 * i + j) % 7;
      if (arrangement === 1) {
        vases.add(m.clay, .117, .29, .117, mid - .09, y, .25);
        bowls.add(m.brass, .108, .058, .108, mid + .16, y, .296);
      } else if (arrangement === 4) {
        vases.add(m.ink, .099, .31, .099, mid + .104, y, .24);
        vases.add(m.oak, .069, .179, .069, mid - .103, y, .267);
      } else if (arrangement === 0 || arrangement === 3) {
        const offset = (m.rand() - .5) * .28;
        for (let l = 0; l < 3; l++) {
          const bx = mid + offset + .03 * m.rand();
          const binding = l === 1 ? m.ink : l === 2 ? m.trim : m.planter;
          box(binding, .37 - l * .018, .05, .24, bx, y + .025 + l * .051, .269);
          box(m.brass, .105, .004, .002, bx, y + .025 + l * .051, .39);
          for (const sign of sides) box(m.brass, .005, .044, .002, bx + sign * .148, y + .025 + l * .051, .39);
        }
        if (arrangement === 0) bowls.add(m.ink, .117, .058, .117, mid + offset, y + .153, .25);
      } else {
        const bindings = [m.ink, m.trim, m.stone, m.oak, m.planter];
        let bx = edge + .08 + (step - .55) * m.rand();
        const volumes = 5 + Math.floor(5 * m.rand());
        for (let l = 0; l < volumes; l++) {
          const w = .022 + .026 * m.rand(), h = .232 + .122 * m.rand();
          box(bindings[Math.floor(m.rand() * bindings.length)], w - .002, h, .226, bx + w / 2, y + h / 2, .265);
          for (const t of [.13, .77, .83]) box(m.brass, w - .008, .003, .003, bx + w / 2, y + h * t, .379);
          bx += w;
        }
      }
    }
  }
  box(m.oak, width + .06, .105, .47, x, height - .066, .235);
  vases.build();
  bowls.build();
}

function picture(k, group, m, { box, frame }, x, y, width, height, seed, print, panels) {
  const art = surface("#fffef9", .86, 0, { map: painting(seed, m.palette, print, panels, m.dye) });
  const w = width / panels;
  for (let i = 0; i < panels; i++) {
    const mid = x + (i - (panels - 1) / 2) * (w + .098);
    const shade = surfaceShadow(k, m, group, w * 1.77, height * 1.8, .37, false);
    shade.rotation.x = 0;
    shade.position.set(mid - .014, y - .036, .002);
    box(m.dark, w + .052, height + .052, .065, mid, y, .039);
    frame(m.brass, w + .019, height + .019, mid, y, .075, .021);
    const canvas = new T.PlaneGeometry(w, height);
    const uv = canvas.attributes.uv;
    for (let j = 0; j < uv.count; j++) uv.setX(j, (uv.getX(j) + i) / panels);
    k.mesh(group, art, canvas, [mid, y, .073]);
  }
}

function sconce(k, group, m, { box }, x, z = 0) {
  const lamp = new T.PointLight(0xffbd71, .42, 2.1, 1.65);
  lamp.position.copy(group.localToWorld(new T.Vector3(x, 1.84, z + .324)));
  m.lamps.push(lamp);
  box(m.bronze, .095, .338, .128, x, 1.78, z + .064);
  k.cylinder(group, m.opal, .038, .038, .45, [x, 1.8, z + .153], 24);
  for (const sign of sides) k.cylinder(group, m.brass, .043, .043, .023, [x, 1.8 + sign * .236, z + .153], 24);
}

function cornice(m, { box }, span, height) {
  box(m.trim, span, .146, .046, 0, .073, .024);
  box(m.trim, span, .022, .037, 0, .176, .019);
  for (const [dy, h, d] of [[.263, .028, .047], [.189, .058, .096], [.092, .136, .175]]) {
    box(m.trim, span, h, d, 0, height - dy, d / 2);
  }
}

// A deep plaster reveal makes the arch legible from either side on orbit.
function alcove(k, group, m, { box }, span, height, radius) {
  const rise = height - radius - .34;
  const arch = new T.Shape();
  arch.moveTo(-span / 2, 0);
  arch.lineTo(-radius, 0);
  arch.lineTo(-radius, rise);
  arch.absarc(0, rise, radius, pi, 0, true);
  arch.lineTo(radius, 0);
  arch.lineTo(span / 2, 0);
  arch.lineTo(span / 2, height);
  arch.lineTo(-span / 2, height);
  arch.closePath();
  const plasterwork = new T.ExtrudeGeometry(arch, {
    depth: .206, curveSegments: 48, bevelSize: .008, bevelThickness: .008, bevelSegments: 3,
  });
  k.mesh(group, m.trim, plasterwork, [0, 0, 0]);
  // The garden suite has no print over the fan headboard. Inlay the
  // plaster instead, tracing the arch down to the skirting.
  if (radius > 2) {
    for (const inset of [.095, .164]) {
      const r = radius - inset;
      k.mesh(group, m.brass, new T.RingGeometry(r - .008, r + .008, 72, 1, 0, pi), [0, rise, .009]);
      for (const sign of sides) box(m.brass, .016, rise, .009, sign * r, rise / 2, .0045);
    }
  }
  for (const sign of sides) {
    const w = span / 2 - radius;
    box(m.stone, w - .01, .154, .066, sign * (radius + w / 2), .077, .23);
  }
}

function feature(k, group, m, j, span, height, design, seed, side) {
  const { box, frame } = j;
  const bed = design.type === "bed";
  const arch = design.wall === "arch";
  const oak = design.wall === "oak";
  const shelves = ["P20326", "P20331PC6", "P20328", "P62721PC2", "P61602", "P20327"].includes(design.sku);
  const offset = !bed && !arch && (oak || shelves) ? .46 * side : 0;
  box(m.wall, span, height, .12, 0, height / 2, -.06);
  if (arch) {
    alcove(k, group, m, j, span, height, bed ? 2.28 : 1.88);
    if (!bed) {
      box(m.oak, 3.735, .087, .365, 0, .755, .183);
      const shade = surfaceShadow(k, m, group, 6.37, .35, .55, false);
      shade.rotation.x = 0;
      shade.position.set(0, .684, .002);
      const sign = design.sku === "P20302PC3" ? -1 : 1;
      pottery(k, group, m.planter, -sign * 1.32, .799, .193, .123, .337);
      if (design.sku !== "P35067") pottery(k, group, m.clay, -sign * 1.05, .799, .205, .102, .226);
      if (design.sku === "P20327" || design.sku === "P35067") {
        for (let i = 0; i < 3; i++) {
          const y = .821 + .044 * i, x = 1.27 + .018 * i;
          box(i === 1 ? m.trim : m.ink, .362 - .014 * i, .044, .24, x, y, .21);
          for (const end of sides) box(m.brass, .006, .04, .002, x + end * .135, y, .331);
        }
      } else pottery(k, group, m.brass, sign * 1.26, .799, .214, .146, .084, true);
    }
  } else {
    cornice(m, j, span, height);
    if (oak && !shelves) {
      const width = span * (bed ? .25 : .307);
      for (const sign of bed ? sides : [-side]) {
        const start = sign * (span / 2 - width / 2);
        box(m.dark, width, height, .077, start, height / 2, .04);
        const count = Math.ceil(width / .089), step = width / count;
        for (let i = 0; i < count; i++) {
          box(m.oak, step * .69, height, .045, start - width / 2 + (i + .5) * step, height / 2, .1);
        }
        box(m.brass, .022, height, .018, start - sign * width / 2, height / 2, .113);
      }
    } else {
      const centre = bed ? 3.78 : 3.18;
      for (const [w, depth] of [[centre, .031], [centre - .096, .015]]) {
        frame(m.trim, w, height - .78 - (centre - w), offset, height / 2 - .048, depth / 2, depth);
      }
      for (const sign of sides) {
        if (shelves && sign !== side) continue;
        const panel = (span - centre) / 2 - sign * offset;
        frame(m.trim, panel - .32, height - .78, offset + sign * (centre + panel) / 2, height / 2 - .048, .014, .029);
      }
    }
  }
  if (shelves) {
    const books = k.group(group);
    books.position.z = arch ? .215 : 0;
    const shelf = joinery(books);
    const width = span / 2 - (arch ? 2.1 : 1.62);
    library(books, m, shelf, -side * (span / 2 - width / 2 - .068), width, height, 2);
    shelf.build();
  }
  if (!bed) {
    const compact = ["P20326", "P20328", "P35067", "P61601", "P61399"].includes(design.sku);
    const y = compact ? arch ? 1.62 : 1.49 : 1.73;
    picture(k, group, m, j, offset, y, compact ? 2.05 : 2.34, compact ? .976 : 1.22, seed, m.print, m.panels);
  } else if (!arch) {
    // Leave the high, fan-stitched headboards room to breathe.
    picture(k, group, m, j, 0, oak ? 2.44 : 2.27, oak ? 2.05 : 1.74, .66, seed, m.print, m.panels);
  }
  for (const sign of sides) {
    if (shelves && sign !== side && arch) continue;
    const x = sign * (arch || bed ? 2.51 : shelves ? 1.83 : 1.96) + offset;
    sconce(k, group, m, j, x, arch ? .215 : oak && !shelves && (bed || sign === -side) ? .124 : 0);
  }
}

function curtain(k, group, fabric, x, z, width, height, folds, depth) {
  const geo = new T.PlaneGeometry(width, height, folds * 10, 12);
  const { position: p, uv } = geo.attributes;
  const colours = [];
  for (let i = 0; i < p.count; i++) {
    const u = p.getX(i) / width + .5, drop = .5 - p.getY(i) / height;
    const a = 2 * pi * folds * u + .7 * Math.cos(22 * u + .7 * drop) + .75 * drop;
    const shade = (.73 + .27 * Math.cos(a)) * (1 - .24 * drop ** 8 - .37 * (1 - drop) ** 4);
    colours.push(shade, shade, shade);
    // Keep the weave at its physical scale across both the drawn panels
    // and the much wider net. The weighted hem just clears the sill.
    uv.setXY(i, u * width, drop * height);
    p.setXYZ(i, p.getX(i) * (1 + .074 * drop), p.getY(i) + .019 * Math.cos(43 * u) * drop,
      depth * (1 + .23 * drop) * (Math.cos(a) + .17 * Math.cos(2 * a + .31) + .11 * Math.sin(.56 * a)));
  }
  geo.setAttribute("color", new T.Float32BufferAttribute(colours, 3));
  fabric.vertexColors = true;
  geo.computeVertexNormals();
  k.mesh(group, fabric, geo, [x, height / 2 + .024, z]);
}

function windows(k, group, m, { box }, span, height, sections) {
  k.mesh(group, m.outside, new T.PlaneGeometry(span + .16, height + .1), [0, height / 2, -.069]);
  for (const sign of sides) {
    box(m.wall, .64, height, .155, sign * (span / 2 - .32), height / 2, -.075);
    curtain(k, group, m.cloth, sign * (span / 2 - 1.064), .238, 1.114, height - .14, 8, .058);
  }
  curtain(k, group, m.sheer, 0, .122, span - 1.84, height - .15, 32, .025);
  const opening = span - 1.24;
  for (let i = 0; i <= sections; i++) {
    const x = opening * (i / sections - .5), w = i % 2 ? .034 : .054;
    box(m.bronze, w, height, .084, x, height / 2, 0);
    box(m.brass, .006, height, .008, x - w / 2 + .005, height / 2, .046);
    if (i === 1 || i === sections - 1) {
      box(m.brass, .012, .244, .014, x, 1.058, .078);
      for (const y of [.96, 1.156]) box(m.brass, .014, .014, .036, x, y, .06);
    }
  }
  for (const y of [.093, .852, height - .838]) box(m.bronze, opening, .037, .106, 0, y, 0);
  box(m.stone, opening, .094, .225, 0, .047, .02);
  box(m.trim, span, .167, .526, 0, height - .08, .155);
}

// Tapered stems, curved olive leaves and a turned pot. All the foliage uses
// two draws. A leaf curls around its central vein to catch the window light.
function olive(k, tree, m, sprig = false) {
  if (!sprig) {
    // Fluted stoneware or a low, wheel-thrown urn. Shape the existing
    // rings of the lathe, keeping the support and the neck circular.
    const tall = m.carpet === "reed" || m.carpet === "steps" || m.carpet === "rays";
    const pot = vessel(false, 36);
    const p = pot.attributes.position;
    for (let i = 0; i < p.count; i++) {
      const t = p.getY(i), a = Math.atan2(p.getX(i), p.getZ(i));
      const flute = tall ? Math.cos(12 * a) : Math.sin(t * 38);
      const r = (tall ? .213 : .265) * (1 + .032 * flute * Math.sin(pi * t));
      p.setXYZ(i, p.getX(i) * r, t * (tall ? .61 : .48), p.getZ(i) * r);
    }
    pot.computeVertexNormals();
    k.mesh(tree, m.planter, pot);
    k.cylinder(tree, m.bronze, .148, .155, .022, [0, .011, 0], 32);
  }
  const blade = new T.PlaneGeometry(1, 1, 2, 3);
  const p = blade.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const x = p.getX(i), y = p.getY(i);
    p.setXYZ(i, x * Math.cos(3.12 * y), y, .49 * y * y + .14 * Math.abs(x));
  }
  blade.computeVertexNormals();
  const [trunks, branches, twigs, count] = sprig ? [2, 3, 3, 5] : [4, 6, 7, 8];
  const leaf = new T.InstancedMesh(blade, surface("#ffffff", .85, 0, { side: T.DoubleSide }), trunks * branches * twigs * count);
  const bark = new T.InstancedMesh(new T.CylinderGeometry(.63, 1, 1, 6), m.oak, trunks * (2 + branches * (twigs + 1)));
  tree.add(bark, leaf);
  leaf.receiveShadow = bark.receiveShadow = true;
  const { rand } = m;
  const eucalyptus = m.print === "fronds" || m.carpet === "contour";
  const tones = (eucalyptus
    ? ["#3b513d", "#61735c", "#809276", "#94a17f", "#324939"]
    : ["#4c5528", "#666932", "#84863c", "#898f55", "#394122"]).map(c => new T.Color(c));
  const pose = new T.Object3D(), up = new T.Vector3(0, 1, 0);
  let stems = 0, leaves = 0;
  function branch(a, b, r) {
    const axis = b.clone().sub(a);
    pose.position.lerpVectors(a, b, .5);
    pose.scale.set(r, axis.length(), r);
    pose.quaternion.setFromUnitVectors(up, axis.normalize());
    pose.updateMatrix();
    bark.setMatrixAt(stems++, pose.matrix);
  }
  for (let i = 0; i < trunks; i++) {
    const base = new T.Vector3(0, sprig ? .46 : .47, 0);
    const trunk = new T.Vector3((i - (trunks - 1) / 2) * .172, (sprig ? .63 : .992) + rand() * .525, rand() * .32 - .16);
    const neck = base.clone().setY(.62);
    const bend = neck.lerp(trunk, .27).add(new T.Vector3(-.03, .023, .013));
    branch(base, bend, .021);
    branch(bend, trunk, .014);
    for (let j = 0; j < branches; j++) {
      const t = rand() * 2 * pi, length = .185 + rand() * .286;
      const end = trunk.clone().add(new T.Vector3(length * Math.cos(t), .24 + rand() * .553, length * Math.sin(t)));
      branch(trunk, end, .009);
      for (let q = 0; q < twigs; q++) {
        const a = rand() * 2 * pi;
        const start = trunk.clone().lerp(end, .15 + rand() * .84);
        const tip = start.clone().add(new T.Vector3(.17 * Math.cos(a), rand() * .27, .17 * Math.sin(a)));
        branch(start, tip, .003);
        for (let n = 0; n < count; n++) {
          const angle = a + 2.4 * n;
          const v = new T.Vector3(Math.sin(angle), rand() * 1.8 - .5, Math.cos(angle)).normalize();
          const l = .091 + rand() * .081;
          pose.position.lerpVectors(start, tip, n / count).addScaledVector(v, l / 2);
          pose.scale.set((eucalyptus ? .06 : .026) + rand() * .024, eucalyptus ? l * .84 : l, .064);
          if (sprig) pose.scale.multiplyScalar(1.42);
          pose.quaternion.setFromUnitVectors(up, v);
          pose.rotateY(rand() * pi);
          pose.updateMatrix();
          leaf.setColorAt(leaves, tones[Math.floor(rand() * tones.length)]);
          leaf.setMatrixAt(leaves++, pose.matrix);
        }
      }
    }
  }
}

// The styling sits outside the measured products, so it never changes the
// camera fit, product dimensions or shopping pins. Origins are the measured
// table centres. The nested tables and recessed tops have their own offsets.
function tabletop(k, styling, m, design, frames) {
  const { type, sku } = design;
  const dining = type === "dining" || type === "round";
  const top = dining ? frames.primary : frames.companion;
  if (!top || type === "chair" || sku === "P35067") return;
  const desk = k.group(styling);
  top.getCenter(desk.position);
  desk.position.y = top.max.y;
  function ground(parent, x, z, w, d, round) {
    const shade = surfaceShadow(k, m, parent, w, d, .41, round);
    shade.position.set(x, .001, z);
  }
  function books(x, z, scale = 1) {
    const stack = k.group(desk);
    stack.position.set(x, 0, z);
    stack.scale.setScalar(scale);
    stack.rotation.y = -.13;
    const titles = {
      fronds: ["B O T A N I C A", "The Garden"],
      grove: ["S I L V A", "The Olive Grove"],
      eclipse: ["O R B I T", "Still Life"],
      arches: ["P O R T I C O", "Light & Space"],
      coast: ["T I D E L I N E S", "The Cape"],
    };
    for (let i = 0; i < 2; i++) {
      const book = k.group(stack);
      book.position.set(0, .046 * i, 0);
      book.rotation.y = i * .193;
      const cover = i ? m.stone : m.ink, w = .338 - .052 * i, d = .24 - .038 * i;
      const j = joinery(book);
      j.box(m.trim, w - .008, .04, d - .008, 0, .023, -.001);
      j.box(cover, w, .046, .005, 0, .023, d / 2 - .0025);
      for (const y of [.0015, .0445]) j.box(cover, w, .003, d, 0, y, 0);
      j.build();
      const spine = surface("#fffdf8", .68, 0, { map: binding(i === 1, titles[m.print][i]) });
      k.mesh(book, spine, new T.PlaneGeometry(w, .046), [0, .023, d / 2 + .0005]);
    }
    if (m.print === "fronds" || m.print === "coast") {
      // The ribbon runs from the top volume down over the page block.
      const ribbon = k.group(stack);
      ribbon.position.set(.085, .092, 0);
      ribbon.rotation.y = .193;
      const j = joinery(ribbon);
      j.box(m.planter, .022, .001, .215, 0, .0005, 0);
      j.box(m.planter, .022, .056, .001, 0, -.027, .107);
      j.build();
    } else pottery(k, stack, m.brass, 0, .092, 0, .069, .037, true);
    ground(stack, 0, 0, .58, .417, false);
  }
  function vase(x, z, scale, paint, stems = false) {
    const pot = k.group(desk);
    pot.position.set(x, 0, z);
    pot.scale.setScalar(scale);
    pottery(k, pot, paint, 0, 0, 0, .083, .159);
    if (stems) {
      const sprig = k.group(pot);
      sprig.position.y = .059;
      sprig.scale.setScalar(.193);
      olive(k, sprig, m, true);
    }
    ground(pot, 0, 0, .237, .237, true);
  }
  function bowl(x, z, size, paint) {
    // Shallow fluted dishes and the lip of the glaze share one silhouette.
    const dish = vessel(true, 36);
    const p = dish.attributes.position;
    for (let i = 0; i < p.count; i++) {
      const a = Math.atan2(p.getX(i), p.getZ(i)), t = p.getY(i);
      const r = size * (1 + (paint === m.brass ? 0 : .055) * t * Math.cos(9 * a));
      p.setXYZ(i, r * p.getX(i), t * size * .47, r * p.getZ(i));
    }
    dish.computeVertexNormals();
    k.mesh(desk, paint, dish, [x, 0, z]);
    ground(desk, x, z, size * 2.43, size * 2.43, true);
  }
  if (type === "bed") {
    // The Antoinette stone is inset below its leather rim.
    if (sku === "P62686PC4") desk.position.y -= .006;
    books(0, 0, .72);
    const lamp = k.group(styling);
    lamp.position.set(-desk.position.x, desk.position.y, desk.position.z - .042);
    pottery(k, lamp, sku === "P36410PC2" ? m.ink : m.clay, 0, 0, 0, .092, .182);
    k.cylinder(lamp, m.brass, .018, .018, .084, [0, .212, 0], 24);
    const linen = surface("#e8d2ac", .98, 0, { map: m.cloth.map, emissive: "#ffcb81", side: T.DoubleSide });
    m.lampshade = linen;
    k.mesh(lamp, linen, new T.CylinderGeometry(.113, .154, .183, 48, 1, true), [0, .316, 0]);
    k.ball(lamp, m.opal, [.087, .108, .087], [0, .285, 0]);
    const bulb = new T.PointLight(0xffbb75, .21, 1.43, 1.5);
    bulb.position.copy(lamp.position).y += .309;
    m.bulb = bulb;
    ground(lamp, 0, 0, .24, .24, true);
    return;
  }
  switch (sku) {
    case "P35043PC2": vase(-.359, -.032, 1.29, m.clay, true); bowl(.328, .035, .159, m.ink); break;
    case "P61399": bowl(-.268, -.03, .14, m.clay); break;
    case "P61601": vase(.196, -.104, .99, m.ink, true); break;
    case "P61602": vase(-.467, -.04, 1.37, m.ink, true); vase(-.215, .035, .88, m.clay); break;
    case "P62721PC2": vase(.481, .04, 1.24, m.clay, true); bowl(-.424, -.048, .18, m.brass); break;
    case "P62698PC2": vase(.374, -.08, 1.4, m.ink); vase(.113, .014, .82, m.clay); break;
    case "P62699PC3": bowl(-.206, .106, .164, m.ink); bowl(.054, .041, .082, m.planter); break;
    case "P20301PC3":
      desk.position.y -= .001;
      vase(.433, 0, .81, m.clay, true);
      break;
    case "P60867PC2": books(-.252, .025, .81); break;
    case "P20307PC3": books(-.126, -.347); vase(.366, -.309, .87, m.ink, true); break;
    case "P20302PC3": vase(.207, -.083, .92, m.clay, true); bowl(-.179, .039, .107, m.brass); break;
    case "P20328":
      desk.position.y -= .02;
      bowl(.092, -.08, .109, m.clay);
      break;
    case "P20326": books(-.256, .042); vase(.286, -.071, .86, m.ink, true); break;
    case "P20327":
      desk.position.y -= .005;
      books(.069, 0, .78);
      break;
    case "P20329": books(.221, 0, .91); vase(-.229, -.012, .81, m.clay, true); break;
  }
}

function flooring(k, scene, m, seed, width, depth, centre, oval) {
  const parquetMap = parquet(seed);
  parquetMap.repeat.set(10, 10);
  const floor = surface(m.palette.floor, .54, 0, { map: parquetMap, bumpMap: parquetMap, bumpScale: .001 });
  const base = k.mesh(scene, floor, new T.PlaneGeometry(30, 30), [0, floorY, 0]);
  base.rotation.x = -pi / 2;
  base.castShadow = false;
  const map = weave(seed, m.palette.wool, oval, m.carpet, m.dye);
  const pile = surface("#fffdf8", .98, 0, { map, bumpMap: map, bumpScale: .0034 });
  const rug = oval
    ? new T.CylinderGeometry(.5, .5, -floorY, 128).scale(width, 1, depth)
    : new T.BoxGeometry(width, -floorY, depth);
  k.mesh(scene, pile, rug, [centre.x, floorY / 2, centre.z]).castShadow = false;
}

function pendants(k, group, m, width, height, round) {
  const count = round ? 3 : width < 2 ? 1 : 5;
  for (let i = 0; i < count; i++) {
    const a = 2 * pi * i / count;
    const x = round ? .264 * Math.cos(a) : .322 * (i - (count - 1) / 2);
    const z = round ? .264 * Math.sin(a) : 0;
    const y = 2.42 + .12 * Math.sin(i * 2);
    k.cylinder(group, m.bronze, .005, .005, height - y, [x, (height + y) / 2, z], 8);
    k.cylinder(group, m.brass, .042, .042, .12, [x, y + .121, z], 18);
    k.ball(group, m.opal, [.262, .233, .262], [x, y, z]);
  }
}

// A fixed shadow-only copy of the window keeps the afternoon light stationary
// when the window cuts away. Transparent meshes also skip the depth pass.
function windowShadows(k, scene, side, span, depth, mid, height, sections) {
  const shade = new T.MeshBasicMaterial({ colorWrite: false, depthWrite: false, transparent: true });
  const screen = k.group(scene);
  screen.position.set(side * span / 2, floorY, mid);
  screen.rotation.y = -side * pi / 2;
  const { box, build } = joinery(screen);
  const opening = depth - 1.24;
  for (let i = 1; i < sections; i++) {
    box(shade, .031, height, .038, opening * (i / sections - .5), height / 2, 0);
  }
  for (const sign of sides) box(shade, 8, 12, .04, sign * (opening / 2 + 3.28), 5, 0);
  box(shade, opening, 8, .04, 0, height + 3.83, 0);
  box(shade, opening, .029, .04, 0, height - .838, 0);
  build();
  screen.traverse(part => { part.castShadow = true; });
}

function lighting(scene, m, side, span, mid, height) {
  const sun = new T.DirectionalLight();
  sun.position.set(side * 8, 4.1, 3.42);
  sun.castShadow = true;
  sun.shadow.mapSize.set(2048, 2048);
  Object.assign(sun.shadow.camera, { left: -5.8, right: 5.8, top: 5.1, bottom: -5.1, near: .1, far: 22 });
  sun.shadow.bias = -.00015;
  sun.shadow.normalBias = .004;
  sun.shadow.radius = 4.2;
  const sky = new T.HemisphereLight(0xfff9f4, 0xc4997a);
  RectAreaLightUniformsLib.init();
  const windowLight = new T.RectAreaLight(0xfff8ef, 4, 4.78, height * .78);
  windowLight.position.set(side * (span / 2 - .33), height / 2, mid);
  windowLight.lookAt(0, 1.3, mid);
  const bounce = new T.PointLight(0xffd69f, 1.86, 8, 2);
  bounce.position.set(-side * .26, 3.2, .55);
  scene.add(sun, sky, windowLight, bounce, ...m.lamps);
  if (m.bulb) scene.add(m.bulb);
  // Keep the count of lights independent of cutaways and of the light preset.
  return (evening) => {
    scene.background?.set(evening ? "#504438" : "#ede6d9");
    scene.environmentIntensity = evening ? .13 : .187;
    sky.intensity = evening ? .325 : .49;
    sky.color.set(evening ? 0xb5c9fb : 0xfff9f4);
    sun.intensity = evening ? .19 : 4.73;
    sun.color.set(evening ? 0x9bb7ff : 0xffedcd);
    bounce.intensity = evening ? 10.3 : 1.42;
    windowLight.intensity = evening ? .95 : 4.36;
    windowLight.color.set(evening ? 0x9eb7ff : 0xfff8ef);
    if (m.bulb) {
      m.bulb.intensity = evening ? .52 : .078;
      m.lampshade.emissiveIntensity = evening ? 1.36 : .25;
    }
    for (const lamp of m.lamps) lamp.intensity = evening ? 1.88 : .43;
    m.shelf.emissiveIntensity = evening ? .43 : .11;
    m.sheer.emissiveIntensity = evening ? .027 : .42;
    m.outside.color.setRGB(...(evening ? [.036, .081, .243] : [2.28, 2.19, 2.02]));
  };
}

export function interior(k, scene, design, size, centre = new T.Vector3(), frames) {
  const seed = Number(design.sku.slice(1, 6));
  const m = finishes(k, palettes[design.scheme], seed, design.sku);
  const side = seed % 2 ? -1 : 1;
  const glazed = design.wall === "glazing";
  const round = design.type === "round";
  const dining = design.type === "dining" || round;
  const bed = design.type === "bed";
  const span = Math.max(7.6, size.x + 4.25);
  const height = design.wall === "arch" ? 3.94 : 3.63;
  const width = Math.max(3.41, size.x + 1.26);
  const length = round ? width : Math.max(2.84, size.z + 1.22);
  const back = bed ? -size.z / 2 - .76 : Math.min(-2.31, centre.z - length / 2 - .98);
  const front = Math.max(3.81, centre.z + length / 2 + 1.46);
  const depth = front - back, mid = (front + back) / 2;
  const sections = 5 + seed % 3;
  const architecture = k.group(scene);
  const walls = [];
  function wall(x, z, angle, decorate) {
    const group = k.group(architecture);
    group.position.set(x, floorY, z);
    group.rotation.y = angle;
    const boards = joinery(group);
    decorate(group, boards);
    // Portrait cameras may look over the cornice. Continue the plaster so
    // neither the edge of the sky plane nor the scene background shows.
    const width = x === 0 ? span : depth;
    boards.box(m.trim, width + 32, 10, .15, 0, height + 5, -.046);
    // Keep an adjoining wall continuous in the sliver of view that opens
    // at a corner when the camera is just beyond one of its neighbours.
    for (const sign of sides) {
      const centre = sign * (width / 2 + 8);
      boards.box(m.wall, 16, height, .1, centre, height / 2, -.05);
      boards.box(m.trim, 16, .146, .046, centre, .073, .024);
      boards.box(m.trim, 16, .022, .037, centre, .176, .019);
    }
    boards.build();
    const normal = new T.Vector3(0, 0, 1).applyQuaternion(group.quaternion);
    walls.push({ group, normal, threshold: group.position.dot(normal) + .58 });
  }
  wall(0, back, 0, (g, j) => {
    if (design.sku === "P20329") {
      const cabinet = 2.36;
      const windowGroup = k.group(g);
      windowGroup.position.x = side * cabinet / 2;
      const panes = joinery(windowGroup);
      windows(k, windowGroup, m, panes, span - cabinet, height, sections - 1);
      panes.build();
      library(g, m, j, -side * (span - cabinet) / 2, cabinet, height, 2);
    } else if (glazed) windows(k, g, m, j, span, height, sections + 1);
    else feature(k, g, m, j, span, height, design, seed, side);
  });
  wall(side * span / 2, mid, -side * pi / 2, (g, j) => windows(k, g, m, j, depth, height, sections));
  wall(-side * span / 2, mid, side * pi / 2, (g, j) => {
    j.box(m.wall, depth, height, .12, 0, height / 2, -.06);
    cornice(m, j, depth, height);
    library(g, m, j, side * .465, depth - 2.17, height, 4);
    j.frame(m.trim, 1.08, height - .78, -side * (depth / 2 - .84), height / 2, .012, .024);
  });
  wall(0, front, pi, (g, j) => {
    j.box(m.wall, span, height, .12, 0, height / 2, -.06);
    cornice(m, j, span, height);
    picture(k, g, m, j, 0, 1.86, 2.47, 1.21, seed + 17,
      glazed ? m.print : m.print === "coast" ? "fronds" : "coast", glazed ? m.panels : 1);
    j.frame(m.trim, 3.26, height - .84, 0, height / 2, .014, .028);
    for (const sign of sides) {
      j.frame(m.trim, 1.56, height - .84, sign * 2.68, height / 2, .014, .028);
      if (glazed) sconce(k, g, m, j, sign * 2.68);
    }
  });

  flooring(k, scene, m, seed, width, length, centre, round);
  const styling = k.group(architecture);
  if (frames) tabletop(k, styling, m, design, frames);
  const tree = k.group(architecture);
  tree.position.set(side * Math.min(span / 2 - .93, width / 2 + .47), floorY, back + 1.08);
  olive(k, tree, m);
  tree.scale.setScalar(bed ? .86 : dining ? .89 : .96);
  const foot = surfaceShadow(k, m, tree, .81, .81, .61, true);
  foot.position.y = .002;
  const ceiling = k.box(scene, m.trim, [30, .08, 30], [0, height + floorY + .04, mid]);
  ceiling.castShadow = false;
  const lamps = k.group(architecture);
  if (dining) pendants(k, lamps, m, size.x, height, round);
  windowShadows(k, scene, side, span, depth, mid, height, sections);
  // The furniture and a fixed window screen cast shadows. Cutaway pieces
  // have local decals instead, so no ghost silhouettes remain in plan.
  architecture.traverse(part => { part.castShadow = false; });
  const cutaway = (eye, overhead = false, detail = false) => {
    const plan = overhead || (eye.y > height && eye.y > 2.6 * Math.hypot(eye.x, eye.z));
    architecture.visible = !plan;
    styling.visible = !detail && !plan;
    for (const { group, normal, threshold } of walls) group.visible = eye.dot(normal) > threshold;
    ceiling.visible = !plan && eye.y < height - .13;
    lamps.visible = eye.y < 2.35;
    tree.visible = !(side * (eye.x - tree.position.x) > -1 && eye.z < tree.position.z + 1.15);
  };
  cutaway.lights = lighting(scene, m, side, span, mid, height);
  cutaway.lights(false);
  return cutaway;
}

function surfaceShadow(k, m, parent, w, d, opacity, circular) {
  const key = circular ? "roundShadow" : "bookShadow";
  m[key] ??= softShadow(308, 308, 43, circular ? 154 : 48);
  const mat = new T.MeshBasicMaterial({
    color: "#2b180e", map: m[key],
    transparent: true, depthWrite: false, opacity,
  });
  const mesh = k.mesh(parent, mat, new T.PlaneGeometry(w, d));
  mesh.rotation.x = -pi / 2;
  return mesh;
}

// Project just the support geometry into a small local mask. A narrow shadow
// holds the feet and runners on the rug even when the evening sun is dim.
function footprint(size, item, ground) {
  const canvas = document.createElement("canvas");
  const support = document.createElement("canvas");
  const w = canvas.width = support.width = Math.ceil(210 * size.x);
  const h = canvas.height = support.height = Math.ceil(210 * size.z);
  const mask = support.getContext("2d");
  mask.translate(w / 2, h / 2);
  mask.scale(140, 140);
  mask.fillStyle = "#fff";
  item.updateWorldMatrix(true, true);
  const local = item.matrixWorld.clone().invert();
  const a = new T.Vector3(), b = new T.Vector3(), c = new T.Vector3();
  item.traverse(({ geometry, matrixWorld }) => {
    if (!geometry) return;
    if (!geometry.boundingBox) geometry.computeBoundingBox();
    const transform = local.clone().multiply(matrixWorld);
    if (geometry.boundingBox.clone().applyMatrix4(transform).min.y > .025) return;
    const pos = geometry.attributes.position;
    const index = geometry.index;
    function project(point, i) {
      point.fromBufferAttribute(pos, index ? index.getX(i) : i).applyMatrix4(transform);
      return point.y < .025;
    }
    for (let i = 0; i < (index?.count ?? pos.count); i += 3) {
      if (!project(a, i) || !project(b, i + 1) || !project(c, i + 2)) continue;
      mask.beginPath();
      mask.moveTo(a.x, a.z);
      mask.lineTo(b.x, b.z);
      mask.lineTo(c.x, c.z);
      mask.fill();
    }
  });
  const ctx = canvas.getContext("2d");
  if (ground) {
    // Smooth the broad sky shadow separately from the crisp foot contacts.
    const field = document.createElement("canvas");
    field.width = field.height = groundSize;
    const source = field.getContext("2d");
    const pixels = source.createImageData(groundSize, groundSize);
    pixels.data.fill(255);
    for (let i = 0; i < ground.length; i++) pixels.data[i * 4 + 3] = ground[i];
    source.putImageData(pixels, 0, 0);
    ctx.globalAlpha = .82;
    ctx.filter = "blur(9px)";
    ctx.drawImage(field, 0, 0, w, h);
  } else {
    ctx.globalAlpha = .36;
    ctx.drawImage(softShadow(306, 306, 51, 52).image, 0, 0, w, h);
  }
  for (const [blur, opacity] of [[5, .61], [1.4, .8]]) {
    ctx.globalAlpha = opacity;
    ctx.filter = "blur(" + blur + "px)";
    ctx.drawImage(support, 0, 0);
  }
  const map = new T.CanvasTexture(canvas);
  map.anisotropy = 4;
  return map;
}

export function contact(k, scene) {
  // The repeated chairs share a size object, geometry and one contact map.
  const surfaces = new Map();
  return (size, x, z, angle, item, ground) => {
    if (!surfaces.has(size)) {
      surfaces.set(size, new T.MeshBasicMaterial({
        color: "#2b180e", map: footprint(size, item, ground), transparent: true, depthWrite: false,
      }));
    }
    const mesh = k.mesh(scene, surfaces.get(size), new T.PlaneGeometry(size.x * 1.5, size.z * 1.5), [x, .001, z]);
    mesh.rotation.set(-pi / 2, angle, 0, "YXZ");
  };
}
