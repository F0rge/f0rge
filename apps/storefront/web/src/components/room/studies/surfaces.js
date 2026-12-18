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
  // Slightly uneven spun yarn, with alternating over-under crossings and
  // longer slubs of lighter and darker thread in the two directions.
  return tile(384, 384, linen ? .23 : .31, linen ? .22 : .32, (u, v, fuzz, relief, i) => {
    const a = u + .005 * noise(u, v, 32, 8);
    const b = v + .005 * noise(v, u, 32, 8);
    const weave = Math.cos(96 * Math.PI * a) * Math.cos(96 * Math.PI * b);
    const slub = noise(a, b, 128, 16) + noise(b, a, 128, 8);
    const fibre = noise(a, b, 64) + .55 * noise(a, b, 32);
    relief[i] = .31 * weave + .4 * slub + .55 * fuzz + .46 * fibre;
    const colour = 43 * slub + 44 * fibre + 64 * fuzz + 22 * weave;
    return linen ? 234 + .62 * colour : 225 + colour;
  });
}

// Distances to two neighbouring pores form the fine creases of pebbled hide.
function leather() {
  const noise = field(996);
  const rand = random(1034);
  const seeds = new Float32Array(64 * 64 * 2);
  for (let i = 0; i < seeds.length; i++) seeds[i] = .08 + .84 * rand();
  return tile(384, 384, .165, .24, (u, v, grain, relief, i) => {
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
    const ridge = Math.min(1, (Math.sqrt(second) - Math.sqrt(first)) * 4);
    relief[i] = .72 * ridge - .5 * first + .25 * grain;
    return 222 + 20 * ridge + 13 * grain + 17 * noise(u, v, 8);
  });
}

function veneer() {
  const noise = field(324);
  return tile(1024, 512, 1.44, .095, (u, v, grain, relief, i) => {
    const t = v + .034 * noise(u, v, 4, 8) + .006 * noise(u, v, 8, 32) + .0013 * noise(u, v, 32, 64);
    const rings = noise(u, t, 2, 32) + .66 * noise(u, t, 4, 64) + .45 * noise(u, t, 4, 128);
    const fibres = noise(u, 2 * t, 16, 256) + .64 * noise(u, t, 32, 256);
    const pores = Math.max(0, noise(u, 2 * t, 128, 256) - .21);
    relief[i] = fibres - 2.8 * pores + .33 * grain;
    return 215 + 54 * rings + 56 * fibres - 112 * pores + 24 * grain;
  });
}

function marble() {
  const noise = field(572);
  // Follow warped mineral bands with a finer, branching seam. The veins
  // lie beneath the polished surface, so they don't emboss the reflection.
  return tile(768, 768, 1, 0, (u, v, grain) => {
    const cloud = noise(u, v, 8) + .44 * noise(u, v, 32);
    const fault = noise(u, v, 64) + .36 * noise(u, v, 128) + .18 * grain;
    const a = u + .24 * noise(v, u, 4) + .086 * cloud + .018 * fault;
    const b = v + .12 * noise(u, v, 4) + .044 * cloud + .012 * fault;
    const band = noise(a, b, 4, 2) + .14 * noise(a, b, 8) + .009 * fault;
    const split = Math.abs(band + .26 * noise(a, b, 4, 8) + .02 * cloud);
    const vein = 100 / (1 + 130 * Math.abs(band)) + 53 / (1 + 240 * split);
    return 250 + 15 * cloud + 9 * grain - vein * (.95 + .55 * fault);
  });
}

export function surface(kind) {
  if (kind === "fabric" || kind === "linen") return cloth(kind === "linen");
  if (kind === "leather") return leather();
  if (kind === "wood") return veneer();
  if (kind === "marble") return marble();
  const noise = field(317);
  if (kind === "metal") {
    return tile(256, 128, .18, .046, (u, v, grain, relief, i) => {
      const brush = noise(u, v, 8, 128) + .42 * noise(u, v, 32, 128);
      relief[i] = brush;
      return 244 + 23 * brush + 5 * grain;
    });
  }
  if (kind === "velvet") {
    return tile(256, 256, .36, .12, (u, v, fuzz, relief, i) => {
      const pile = noise(u, v, 64, 32) + .7 * noise(u, v, 16);
      relief[i] = fuzz + .55 * pile;
      return 229 + 43 * pile + 44 * fuzz;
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
