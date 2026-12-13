import * as T from "three";

// Deterministic fibres, flecks, grain and stone. Repeatable noise avoids hard
// borders at UV seams; the same fine relief can be tinted for different finishes.
function surface(kind) {
  const size = kind === "marble" || kind === "wood" ? 1024 : 512;
  const pixels = new Uint8Array(size * size * 4);
  let seed = 12481;
  function noise() {
    seed = (1664525 * seed + 1013904223) >>> 0;
    return seed / 4294967296 - .5;
  }
  for (let y = 0, i = 0; y < size; y++) {
    const v = 2 * Math.PI * y / size;
    for (let x = 0; x < size; x++) {
      const u = 2 * Math.PI * x / size;
      const grain = noise();
      let value;
      if (kind === "wood") {
        const warp = 3 * Math.sin(u + v) + 1.5 * Math.sin(4 * v - u) + .8 * Math.cos(11 * v + u);
        value = 220 + 9 * Math.sin(12 * v + warp) + 10 * Math.sin(57 * v + 3 * warp) + 17 * grain;
      } else if (kind === "marble") {
        const wave = v + 2 * u + .7 * Math.sin(u + v) + .2 * Math.sin(5 * v - 3 * u)
          + .07 * Math.cos(8 * u + 11 * v) + .027 * Math.sin(21 * u - 31 * v) + .045 * grain;
        const vein = Math.abs(Math.sin(wave));
        value = 244 - 49 * Math.exp(-vein * 30) - 25 * Math.exp(-vein * 4) + grain * 7;
      } else if (kind === "fabric" || kind === "linen") {
        value = 228 + grain * 28 + Math.sin(u * 128) * Math.cos(v * 128) * 21;
      } else {
        value = 238 + grain * (kind === "leather" ? 28 : 18);
      }
      const c = Math.max(0, Math.min(255, value));
      pixels[i++] = c;
      pixels[i++] = c;
      pixels[i++] = c;
      pixels[i++] = 255;
    }
  }
  const map = new T.DataTexture(pixels, size, size);
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.anisotropy = 4;
  map.magFilter = T.LinearFilter;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.generateMipmaps = true;
  map.needsUpdate = true;
  return map;
}

const finish = {
  // roughness, metalness, bump depth
  fabric: [.95, 0, .0028], linen: [.88, 0, .002], velvet: [.79, 0, .0007],
  leather: [.48, 0, .0016], wood: [.46, 0, .001], marble: [.19, .035, .0002],
  stone: [.83, 0, .002], ceramic: [.23, 0], matte: [.77, 0],
  metal: [.27, .88], brass: [.24, .93], chrome: [.115, .99], mirror: [.055, 1],
};

export function materials() {
  const textures = new Map();
  const paints = new Map();
  return (kind, color) => {
    const key = kind + color;
    if (paints.has(key)) return paints.get(key);
    let paint;
    if (kind === "glass") {
      // Preserve silhouettes through overlapping clear panels without a second
      // full-resolution transmission pass on each frame.
      paint = new T.MeshPhysicalMaterial({
        color, transparent: true, opacity: .31, depthWrite: false, side: T.DoubleSide,
        roughness: .075, metalness: .17, clearcoat: 1, envMapIntensity: 1.5,
      });
    } else {
      const [roughness, metalness, depth] = finish[kind];
      if (depth && !textures.has(kind)) textures.set(kind, surface(kind));
      const map = textures.get(kind);
      const spec = { color, metalness, roughness, ...(map && { map, bumpMap: map, bumpScale: depth }) };
      paint = kind === "velvet" ? new T.MeshPhysicalMaterial({
        ...spec, sheen: .45, sheenRoughness: .7, sheenColor: new T.Color(color).lerp(new T.Color(0xffffff), .23),
      }) : new T.MeshStandardMaterial(spec);
    }
    paints.set(key, paint);
    return paint;
  };
}
