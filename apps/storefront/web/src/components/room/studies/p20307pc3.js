import * as T from "three";
import { ImprovedNoise } from "three/addons/math/ImprovedNoise.js";
import { channel, flaredArm, scatter } from "./p20328.js";

const { PI, sin, cos } = Math;
const bendRadius = 0.73;
const pitch = 0.42517;

// Form one curved seat between the wings. The tucks fan out across the
// upper back only, so the small inside edge keeps a continuous waterfall.
function cornerSeat() {
  const span = 1.65;
  const seat = channel(span);
  const p = seat.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const t = p.getX(i) / span;
    const y = p.getY(i), z = p.getZ(i);
    const angle = t * PI / 2;
    const groove = Math.min(Math.abs(t), Math.abs(Math.abs(t) - 0.277));
    const tuck = Math.exp(-1650 * groove ** 2) * T.MathUtils.smoothstep(y, 0.393, 0.55);
    const radius = bendRadius - z + 0.019 * tuck * Math.tanh(23 * (z + 0.33));
    p.setXYZ(i, radius * sin(angle), y - 0.02 * tuck, -radius * cos(angle));
  }
  seat.computeVertexNormals();
  return seat;
}

// P20307PC3 / P20302PC3. The 4.5 m width is measured across the two outer
// shoulders. Height and the radius of the turn are estimated from the photos.
export function corner(k, colour) {
  const sofa = k.group();
  const cloth = k.mat("fabric", colour);
  const charcoal = k.mat("fabric", "#727375");
  const cushion = scatter(k, k.group(), cloth);
  function scatterAt(parent, dark) {
    const copy = cushion.clone();
    if (dark) copy.traverse(node => { if (node.isMesh) node.material = charcoal; });
    parent.add(copy);
    return copy;
  }
  const foot = k.mat("wood", "#30241e");
  const panel = channel(pitch + 0.002);
  const arm = flaredArm();
  k.mesh(sofa, cloth, cornerSeat(), [0, 0, 0]);
  k.cylinder(sofa, foot, 0.028, 0.026, 0.038, [0, 0.019, -1.12]);

  for (const sign of [-1, 1]) {
    const side = k.group(sofa);
    const offset = bendRadius * Math.SQRT1_2;
    side.position.set(sign * offset, 0, -offset);
    side.rotation.y = -sign * PI / 4;
    side.scale.x = sign;
    for (let i = 0; i < 4; i++) {
      const centre = pitch * (i + 0.5);
      k.mesh(side, cloth, panel, [centre, 0, 0]);
      k.pipe(side, cloth, [-0.46, -0.25, 0, 0.25, 0.46].map((t) =>
        [centre + pitch * t, 0.669 - 0.064 * t * t, -0.504 + 0.044 * t * t]), 0.0016);
    }
    const edge = 4 * pitch;
    k.mesh(side, cloth, arm, [edge, 0, 0]);
    k.pipe(side, cloth, [-0.476, -0.3, 0, 0.3, 0.476].map((z) =>
      [edge + 0.268 - 0.024 * z * z, 0.609 - 0.072 * z * z, z]), 0.0017);
    for (const z of [-0.418, 0.418]) {
      for (const x of [0.061, edge - 0.051]) {
        k.cylinder(side, foot, 0.028, 0.026, 0.038, [x, 0.019, z]);
      }
    }

    const inner = scatterAt(sofa, sign < 0);
    inner.position.set(sign * 0.185, 0.568, -0.794);
    inner.rotation.set(-0.31, -sign * 0.23, sign * 0.08, "YXZ");
    for (let j = 0; j < 3; j++) {
      const pillow = scatterAt(side, j === 1);
      pillow.position.set(edge - 0.12 - 0.294 * j, 0.57, 0.104 - 0.085 * j);
      pillow.rotation.set(-0.32 - 0.04 * j, -0.86 + 0.29 * j, -0.18 + j * 0.13, "YXZ");
    }
  }
  return sofa;
}

export function main(k) {
  return corner(k, "#e4d8cb");
}

// The Davis slabs have broad, broken grey inclusions rather than parallel veins.
// Bake the mineral pattern once, then wrap it continuously over both eased rims.
function davisMarble(k) {
  const marble = k.mat("matte", "#d0ccc7").clone();
  marble.roughness = 0.19;
  const noise = new ImprovedNoise();
  const width = 384, height = 224;
  const pixels = new Uint8Array(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const x = (i % width) / 58, y = Math.floor(i / width) / 58;
    const grit = noise.noise(x * 26, y * 26, 4);
    const chips = noise.noise(x * 7, y * 7, 2) + 0.32 * grit;
    const band = noise.noise(1.6 * x, y, 0.5) + 0.27 * chips;
    const shade = T.MathUtils.smoothstep(band, 0.22, 0.31);
    const tone = 217 - 55 * band + 32 * chips + 21 * grit - shade * (79 - 65 * chips);
    const c = T.MathUtils.clamp(tone, 42, 255);
    pixels[4 * i] = c - 9 * shade;
    pixels[4 * i + 1] = pixels[4 * i + 2] = c;
    pixels[4 * i + 3] = 255;
  }
  const map = new T.DataTexture(pixels, width, height);
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.generateMipmaps = true;
  map.needsUpdate = true;
  marble.map = map;
  return marble;
}

// Davis P62727PC4. Both tops taper towards the viewer. Depth inferred from
// the oblique views. The two swept steel half-shells open towards each other.
export function accent(k) {
  const pair = k.group();
  const marble = davisMarble(k);
  const steel = k.mat("metal", "#353433").clone();
  steel.metalness = 0.37;
  steel.roughness = 0.58;
  const stone = new T.Shape();
  stone.moveTo(-0.502, 0.355);
  stone.bezierCurveTo(-0.15, 0.355, -0.09, 0.296, 0.502, 0.355);
  stone.bezierCurveTo(0.618, 0.355, 0.674, 0.279, 0.62, 0.173);
  stone.lineTo(0.433, -0.285);
  stone.quadraticCurveTo(0.395, -0.355, 0.319, -0.355);
  stone.lineTo(-0.319, -0.355);
  stone.quadraticCurveTo(-0.395, -0.355, -0.433, -0.285);
  stone.lineTo(-0.62, 0.173);
  stone.bezierCurveTo(-0.674, 0.279, -0.618, 0.355, -0.502, 0.355);
  const top = new T.ExtrudeGeometry(stone, {
    depth: 0.008, bevelThickness: 0.009, bevelSize: 0.009, bevelSegments: 6, curveSegments: 18,
  }).rotateX(-PI / 2);
  top.computeBoundingBox();
  top.scale(0.65 / top.boundingBox.max.x, 1, 1);
  top.computeBoundingBox();
  const { position, uv } = top.attributes;
  for (let i = 0; i < position.count; i++) {
    uv.setXY(i, 0.5 + position.getX(i) / 1.32, 0.5 + position.getZ(i) / 0.75);
  }
  const arc = new T.Shape();
  arc.absarc(0, 0, 0.166, -1.37, 1.37, false);
  arc.absarc(0, 0, 0.15, 1.37, -1.37, true);
  arc.closePath();
  for (const sign of [-1, 1]) {
    const h = sign === 1 ? 0.32 : 0.4;
    const table = k.group(pair);
    table.position.set(-sign * 0.115, 0, sign * 0.335);
    k.mesh(table, marble, top, [0, h - 0.017, 0]);
    const shell = new T.ExtrudeGeometry(arc, {
      depth: h - 0.034, bevelThickness: 0.0015, bevelSize: 0.0015, bevelSegments: 2, curveSegments: 32,
    }).rotateX(-PI / 2);
    for (const side of [-1, 1]) {
      const leg = k.group(table);
      leg.position.set(side * 0.244, 0, -0.041);
      leg.rotation.y = side < 0 ? PI : 0;
      k.mesh(leg, steel, shell, [0, 0.0065, 0]);
      for (const z of [-0.146, 0.146]) {
        k.cylinder(leg, steel, 0.012, 0.012, 0.006, [0.061, 0.003, z], 16);
      }
    }
  }
  return pair;
}
