import * as T from "three";
import { random } from "../viewer/materials.js";

// Periodic value noise. Both lattice dimensions are powers of two. Wrapping
// the neighbours too keeps the dye, relief and mip levels continuous at joins.
function field(seed) {
  const rand = random(seed);
  const values = new Float32Array(256 * 256);
  for (let i = 0; i < values.length; i++) values[i] = rand() - .5;
  return (u, v, columns, rows = columns) => {
    const x = u * columns, y = v * rows;
    const i = Math.floor(x), j = Math.floor(y);
    let s = x - i, t = y - j;
    s *= s * (3 - 2 * s);
    t *= t * (3 - 2 * t);
    const left = i & (columns - 1), right = (i + 1) & (columns - 1);
    const top = (j & (rows - 1)) * 256, bottom = ((j + 1) & (rows - 1)) * 256;
    return (values[top + left] * (1 - s) + values[top + right] * s) * (1 - t)
      + (values[bottom + left] * (1 - s) + values[bottom + right] * s) * t;
  };
}

// A tile in metres. Diffuse values are linear multipliers on the product dye.
// Bake normals once, so zooming or moving the light never reruns the pattern.
function tile(width, height, metres, slope, sample) {
  const pixels = new Uint8ClampedArray(width * height * 4);
  const relief = slope && new Float32Array(width * height);
  const rand = random(3817);
  for (let y = 0, i = 0; y < height; y++) {
    for (let x = 0; x < width; x++, i++) {
      const tone = sample(x / width, y / height, rand() - .5, relief, i);
      pixels[4 * i] = pixels[4 * i + 1] = pixels[4 * i + 2] = tone;
      pixels[4 * i + 3] = 255;
    }
  }

  function texture(data) {
    const map = new T.DataTexture(new Uint8Array(data.buffer), width, height);
    map.userData.metres = true;
    map.repeat.set(1 / metres, width / (height * metres));
    map.wrapS = map.wrapT = T.RepeatWrapping;
    map.anisotropy = 4;
    map.magFilter = T.LinearFilter;
    map.minFilter = T.LinearMipmapLinearFilter;
    map.generateMipmaps = true;
    map.needsUpdate = true;
    return map;
  }

  const map = texture(pixels);
  if (!relief) return { map };
  const normals = new Uint8ClampedArray(pixels.length);
  for (let y = 0, i = 0; y < height; y++) {
    const above = ((y + 1) % height) * width, below = ((y + height - 1) % height) * width;
    for (let x = 0; x < width; x++, i++) {
      const dx = (relief[x ? i - 1 : i + width - 1] - relief[x + 1 < width ? i + 1 : i - width + 1]) * slope;
      const dy = (relief[below + x] - relief[above + x]) * slope;
      const scale = 127 / Math.sqrt(1 + dx * dx + dy * dy);
      normals[4 * i] = 128 + dx * scale;
      normals[4 * i + 1] = 128 + dy * scale;
      normals[4 * i + 2] = 128 + scale;
      normals[4 * i + 3] = 255;
    }
  }
  return { map, normalMap: texture(normals) };
}

function cloth(linen) {
  const noise = field(842);
  return tile(384, 384, linen ? .245 : .34, linen ? .26 : .36, (u, v, fuzz, relief, i) => {
    // Alternate which yarn sits on top. Let individual strands wander
    // slightly so the intersections don't form a rigid diagonal screen.
    const a = u + .009 * noise(u, v, 32, 8) + .002 * fuzz;
    const b = v + .009 * noise(u, v, 8, 32) + .0015 * noise(u, v, 128);
    const warp = Math.cos(96 * Math.PI * a), weft = Math.cos(88 * Math.PI * b);
    const over = .5 + .5 * warp * weft;
    const thread = over * warp * warp + (1 - over) * weft * weft;
    // Clusters of spun fibres remain visible after the individual yarns
    // filter away. Deeper interstices take more dye than the rounded tops.
    const slub = noise(a, b, 128, 16) + noise(a, b, 16, 128);
    const twist = noise(a, b, 64) + .58 * noise(a, b, 32, 16) + .52 * noise(a, b, 16, 32);
    const gap = Math.max(0, .54 - thread - .18 * slub - .27 * twist);
    relief[i] = .54 * thread + .52 * slub + .55 * fuzz + .7 * twist;
    const dye = 34 * slub + 46 * twist + 62 * fuzz - 139 * gap;
    return linen ? 250 + .68 * dye : 248 + dye;
  });
}

// Distances to two neighbouring pores form the fine creases of pebbled hide.
function leather() {
  const noise = field(996);
  const rand = random(1034);
  const seeds = new Float32Array(64 * 64 * 2);
  for (let i = 0; i < seeds.length; i++) seeds[i] = .08 + .84 * rand();
  return tile(384, 384, .205, .28, (u, v, grain, relief, i) => {
    const a = 64 * u + .7 * noise(u, v, 16) + .19 * grain;
    const b = 64 * v + .7 * noise(v, u, 32) + .16 * noise(u, v, 128);
    let first = 5, second = 5;
    for (let y = Math.floor(b) - 1; y <= Math.floor(b) + 1; y++) {
      for (let x = Math.floor(a) - 1; x <= Math.floor(a) + 1; x++) {
        const index = ((y & 63) * 64 + (x & 63)) * 2;
        const dx = x - a + seeds[index], dy = y - b + seeds[index + 1];
        const d = dx * dx + dy * dy;
        if (d < first) {
          second = first;
          first = d;
        } else second = Math.min(d, second);
      }
    }
    const ridge = Math.min(1, (Math.sqrt(second) - Math.sqrt(first)) * 3.4);
    const hide = noise(u, v, 8) + .72 * noise(u, v, 32);
    relief[i] = .87 * ridge - .54 * first + .28 * grain + .56 * hide;
    return 207 + 40 * ridge + 17 * grain + 24 * hide;
  });
}

function veneer() {
  const noise = field(324);
  return tile(768, 384, 1.44, .133, (u, v, grain, relief, i) => {
    // Darker, narrow latewood follows each year's broader growth.
    const t = v + .13 * noise(u, v, 2, 4) + .018 * noise(u, v, 4, 16) + .002 * noise(u, v, 16, 64);
    const rings = noise(u, t, 2, 32) + .65 * noise(u, t, 4, 64);
    const late = .5 + .5 * Math.cos(2 * Math.PI * (38 * t + .74 * rings));
    const line = late * late * late * late;
    const fibres = noise(u, t, 16, 256) + .59 * noise(u, t, 32, 128);
    const pores = Math.max(0, noise(u, t, 64, 256) - .19);
    relief[i] = fibres - 3.2 * pores + .32 * grain - .44 * line;
    return 238 + 90 * rings + 73 * fibres - 147 * pores - 54 * line + 27 * grain;
  });
}

function marble() {
  const noise = field(572);
  // Measure distance to a repeating seam. A diffuse halo survives even
  // at room scale, with a much finer mineral core under the polished face.
  const seam = (t, width) => 1 / (1 + width * Math.abs(t - Math.round(t)));
  return tile(640, 640, 1, 0, (u, v, grain) => {
    const cloud = noise(u, v, 8) + .48 * noise(u, v, 16);
    const fleck = noise(u, v, 64) + .58 * noise(u, v, 128) + .32 * grain;
    const drift = .72 * noise(u, v, 4) + .24 * cloud + .082 * noise(u, v, 32) + .047 * fleck;
    const fault = 2 * u - v + drift + .27;
    const fork = fault + .51 * noise(u, v, 4, 8) + .09 * cloud;
    const hair = 2 * u + v + .55 * noise(v, u, 4) + .5 * drift;
    const band = 98 * seam(fault, 17) + 103 * seam(fault, 160);
    const thread = 145 * seam(fork, 75) + 137 * seam(hair, 97);
    const mineral = band * (.96 + .59 * fleck) + thread * (.96 - .72 * cloud);
    return 270 + 39 * cloud + 18 * fleck - Math.min(205, mineral);
  });
}

export function surface(kind) {
  if (kind === "fabric" || kind === "linen") return cloth(kind === "linen");
  if (kind === "leather") return leather();
  if (kind === "wood") return veneer();
  if (kind === "marble") return marble();
  const noise = field(317);
  if (kind === "metal") {
    return tile(256, 128, .145, .052, (u, v, grain, relief, i) => {
      const brush = noise(u, v, 8, 128) + .54 * noise(u, v, 32, 128);
      const streak = noise(u, v, 4, 32);
      relief[i] = brush + .52 * streak + .21 * grain;
      return 245 + 31 * brush + 16 * streak + 8 * grain;
    });
  }
  if (kind === "velvet") {
    return tile(256, 256, .36, .18, (u, v, fuzz, relief, i) => {
      const lay = noise(u, v, 8) + .47 * noise(u, v, 32);
      const pile = noise(u + .032 * lay, v, 128, 32) + .64 * noise(u, v, 64);
      relief[i] = fuzz + .85 * pile + .46 * lay;
      return 233 + 56 * pile + 27 * lay + 51 * fuzz;
    });
  }
  // Fine trowel marks in lime plaster and sparse flecks in glazed clay.
  const clay = kind === "ceramic";
  return tile(256, 256, clay ? .31 : .82, clay ? .023 : .087, (u, v, grain, relief, i) => {
    const mineral = noise(u, v, 32) + .65 * noise(u, v, 8) + .84 * noise(u, v, 128);
    relief[i] = grain + mineral;
    return clay ? 246 + 14 * grain - (grain > .47 ? 54 : 0) : 236 + 26 * mineral + 30 * grain;
  });
}
