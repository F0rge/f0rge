import * as T from "three";
import { image, pixels } from "./images.js";

// Colour channels use sRGB. Normal and roughness maps are linear data.
// The grain density and UVs are the same as the full detail materials.
const surfaces = {
  walnutMap: ["srgb", 1, 1],
  walnutNormalMap: ["", 1, 1],
  leatherMap: ["srgb", 1, 1],
  leatherNormalMap: ["", 1, 1],
  leatherRoughnessMap: ["", 1, 1],
  steelMap: ["srgb", 1, 3],
  steelNormalMap: ["", 1, 3],
  linen: ["srgb", 3, 5],
  floor: ["srgb", 3.3, 3.3],
  woven: ["srgb", 1, 1],
  wall: ["srgb", 1, 1],
  back: ["srgb", 1, 1],
  ceramic: ["srgb", 1, 1],
  pages: ["srgb", 1, 1],
  bindingDark: ["srgb", 1, 1],
  bindingLight: ["srgb", 1, 1],
  outside: ["srgb", 1, 1],
  art: ["srgb", 1, 1],
};

export async function bakedSurfaces(signal) {
  const maps = {};
  const loading = Object.entries(surfaces).map(async ([name, [color, u, v]]) => {
    const texture = new T.Texture(await image("surface-" + name, signal));
    texture.colorSpace = color;
    texture.repeat.set(u, v);
    texture.wrapS = texture.wrapT = T.RepeatWrapping;
    texture.anisotropy = 4;
    texture.needsUpdate = true;
    maps[name] = texture;
  });
  const probes = ["studio", "day", "night"].map((name) => probe("surface-" + name, signal));
  const [studio, day, night] = await Promise.all([...probes, ...loading]);
  return { maps, studio, day, night };
}

// Restore the linear HDR light probes, preserving values above 1.0.
async function probe(src, signal) {
  const { bytes, width, height } = await pixels(src, signal);
  const lut = Uint16Array.from({ length: 256 }, (_, i) => T.DataUtils.toHalfFloat((2 ** (i / 32) - 1) / 8));
  const values = new Uint16Array(bytes.length);
  for (let i = 0; i < bytes.length; i++) values[i] = i % 4 === 3 ? 0x3c00 : lut[bytes[i]];
  const texture = new T.DataTexture(values, width, height, T.RGBAFormat, T.HalfFloatType);
  texture.mapping = T.CubeUVReflectionMapping;
  texture.magFilter = texture.minFilter = T.LinearFilter;
  texture.needsUpdate = true;
  return texture;
}

export function motionQuality(renderer, items, m) {
  const swaps = [],
    threads = [];
  for (const item of Object.values(items))
    for (const mesh of item.children) {
      if (mesh.userData.orbit) swaps.push([mesh, mesh.geometry, mesh.userData.orbit]);
      if (mesh.material === m.threadSofa || mesh.material === m.threadChair) threads.push(mesh);
    }
  const canvas = renderer.domElement;
  const constrained = navigator.hardwareConcurrency <= 4 || navigator.deviceMemory <= 4;
  const ceiling = constrained ? 320000 : 720000;
  let budget = ceiling,
    previous = 0,
    slow = 0,
    samples = 0;
  function quality(width, height, settled, close) {
    const stamp = performance.now();
    const elapsed = stamp - previous;
    if (!settled && previous && elapsed < 500) {
      // Reduce resolution in steps only on sustained slow frames. Avoid
      // reallocating the drawing buffer on every pointer event.
      if (elapsed > 29) slow++;
      if (++samples === 9) {
        if (slow >= 5) budget = Math.max(150000, Math.floor(budget * 0.6));
        else if (!slow) budget = Math.min(ceiling, Math.floor(budget * 1.15));
        slow = samples = 0;
      }
    }
    previous = settled ? 0 : stamp;
    if (settled) slow = samples = 0;
    const limit = settled ? (constrained ? 1360000 : 2400000) : budget;
    const ratio = Math.min(devicePixelRatio, settled ? 2 : 1.15, Math.sqrt(limit / (width * height)));
    const w = Math.max(1, Math.floor(width * ratio)),
      h = Math.max(1, Math.floor(height * ratio));
    if (canvas.width !== w || canvas.height !== h) renderer.setSize(w, h, false);
    for (const [mesh, full, orbit] of swaps) mesh.geometry = settled || close ? full : orbit;
    for (const thread of threads) thread.visible = settled || close;
  }
  quality.reset = () => {
    budget = ceiling;
    slow = samples = previous = 0;
  };
  return quality;
}
