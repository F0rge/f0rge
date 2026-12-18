import * as T from "three";
import { ImprovedNoise } from "three/addons/math/ImprovedNoise.js";
import { smoothNormals } from "./kit.js";
import { fabric } from "./living.js";
import { channel, tailoredArm, scatter, settle } from "./p20328.js";

const { PI } = Math;
const bendRadius = 0.73;
const pitch = 0.42517;

// P20307PC3 / P20302PC3. The 4.5 m width is measured across the two outer
// shoulders. Height and the radius of the turn are estimated from the photos.
export function corner(k, colour) {
  const sofa = k.group();
  const cloth = fabric(k, colour);
  const charcoal = fabric(k, "#727375");
  const scatters = [scatter(k, k.group(), cloth), scatter(k, k.group(), charcoal, 2.2)];
  function scatterAt(parent, dark) {
    const copy = scatters[Number(dark)].clone();
    parent.add(copy);
    return copy;
  }
  const foot = k.mat("wood", "#30241e");
  const panels = [channel(pitch + 0.002), channel(pitch + 0.002, 0, 2.4)];
  const arm = tailoredArm(k, cloth);
  const bend = k.mesh(sofa, cloth, channel(1.65, bendRadius));
  const pair = [];
  k.cylinder(sofa, foot, 0.028, 0.026, 0.038, [0, 0.019, -1.12]);

  for (const sign of [-1, 1]) {
    const side = k.group(sofa);
    const offset = bendRadius * Math.SQRT1_2;
    side.position.set(sign * offset, 0, -offset);
    side.rotation.y = -sign * PI / 4;
    side.scale.x = sign;
    const seats = [], pillows = [];
    for (let i = 0; i < 4; i++) {
      const centre = pitch * (i + 0.5);
      seats.push(k.mesh(side, cloth, panels[i % 2], [centre, 0, 0]));
    }
    const edge = 4 * pitch;
    const end = arm.clone();
    end.position.x = edge;
    side.add(end);
    for (const z of [-0.418, 0.418]) {
      for (const x of [0.061, edge - 0.051]) {
        k.cylinder(side, foot, 0.028, 0.026, 0.038, [x, 0.019, z]);
      }
    }

    const inner = scatterAt(sofa, sign < 0);
    inner.position.set(sign * 0.174, 0.542, -0.777 + sign * .023);
    pair.push(inner);
    inner.rotation.set(-0.31 + sign * .052, -sign * 0.23, sign * 0.11, "YXZ");
    for (let j = 0; j < 3; j++) {
      const pillow = scatterAt(side, j === 1);
      pillow.position.set(edge - 0.101 - 0.297 * j, 0.544, 0.077 - 0.083 * j + .011 * sign);
      pillows.push(pillow);
      pillow.rotation.set(-0.27 - 0.04 * j, -0.86 + 0.29 * j + .04 * sign, -0.18 + j * 0.13 + .09 * sign, "YXZ");
    }
    settle(seats, pillows);
  }
  settle([bend], pair);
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
  const width = 640, height = 768;
  const pixels = new Uint8Array(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const u = (i % width) / 104, v = Math.floor(i / width) / 104;
    const grit = noise.noise(u * 39, v * 39, 4);
    const chips = noise.noise(u * 9, v * 9, 2) + 0.37 * grit;
    const drift = noise.noise(u * 1.35, v * 1.35, 7) + 0.24 * chips;
    const x = u + 0.32 * drift, y = v + 0.53 * u + 0.38 * drift;
    const layer = noise.noise(1.21 * x, 1.48 * y, 0.5);
    const band = layer + 0.29 * chips + 0.14 * drift;
    const shade = T.MathUtils.smoothstep(band, 0.16, 0.29);
    const fault = noise.noise(0.7 * x, 1.9 * y, 3) + 0.11 * layer;
    const vein = 85 / (1 + 98 * Math.abs(fault)) + 48 / (1 + 125 * Math.abs(fault + 0.35 * chips));
    const tone = 226 - 60 * layer + 33 * chips + 21 * grit - shade * (88 - 74 * chips)
      - vein * (0.79 + 0.52 * drift);
    const c = T.MathUtils.clamp(tone, 38, 255);
    pixels[4 * i] = c - 5 * shade;
    pixels[4 * i + 1] = pixels[4 * i + 2] = c;
    pixels[4 * i + 3] = 255;
  }
  const map = new T.DataTexture(pixels, width, height);
  map.minFilter = T.LinearMipmapLinearFilter;
  map.magFilter = T.LinearFilter;
  map.generateMipmaps = true;
  map.anisotropy = 4;
  map.repeat.set(1 / 1.36, 1 / 1.56);
  map.offset.set(.5,.5);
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
  steel.metalness = 0.47;
  steel.roughness = 0.42;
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
  smoothNormals(top);
  // Cut the pair from separate areas of the same slab. Continue the
  // inclusions across the bevel and onto the narrow sawn edge.
  function slab(sign) {
    const cut = top.clone();
    const { position, uv } = cut.attributes;
    for (let i = 0; i < position.count; i++) {
      const drop = 0.017 - position.getY(i);
      uv.setXY(i, position.getX(i) + drop * 0.64, sign * .39 + position.getZ(i) + drop * 0.73);
    }
    return cut;
  }
  const arc = new T.Shape();
  arc.absarc(0, 0, 0.166, -1.37, 1.37, false);
  arc.absarc(0, 0, 0.15, 1.37, -1.37, true);
  arc.closePath();
  for (const sign of [-1, 1]) {
    const h = sign === 1 ? 0.32 : 0.4;
    const table = k.group(pair);
    table.position.set(-sign * 0.115, 0, sign * 0.335);
    k.mesh(table, marble, slab(sign), [0, h - 0.017, 0]);
    // The thin dark backing sits just inside the white eased edge.
    const backing = new T.ExtrudeGeometry(stone, {
      depth: .003, bevelEnabled: false, curveSegments: 12,
    }).rotateX(-PI / 2).scale(.995, 1, .993);
    k.mesh(table, steel, backing, [0, h - .029, 0]);
    const shell = new T.ExtrudeGeometry(arc, {
      depth: h - 0.037, bevelThickness: 0.0015, bevelSize: 0.0015, bevelSegments: 2, curveSegments: 32,
    }).rotateX(-PI / 2);
    smoothNormals(shell);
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
