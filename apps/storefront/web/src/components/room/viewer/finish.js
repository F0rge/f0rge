import * as T from "three";

// Tileable microstructure in real-world UVs. Keep pores in the normals so highlights
// move over them. The colour alone has only slight dye and grain variation.
function field(seed) {
  let state = seed;
  const data = Float32Array.from(
    { length: 256 * 256 },
    () => (state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296 - 0.5,
  );
  return (x, y, w = 256, h = 256) => {
    const U = Math.floor(x),
      V = Math.floor(y),
      a = U & (w - 1),
      b = V & (h - 1),
      c = (U + 1) & (w - 1),
      d = (V + 1) & (h - 1);
    let u = x - U,
      v = y - V;
    u = u * u * (3 - 2 * u);
    v = v * v * (3 - 2 * v);
    return (
      (data[a + 256 * b] * (1 - u) + data[c + 256 * b] * u) * (1 - v) +
      (data[a + 256 * d] * (1 - u) + data[c + 256 * d] * u) * v
    );
  };
}
function map(w, h, pixels, color = false) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const c = canvas.getContext("2d");
  c.putImageData(new ImageData(pixels, w, h), 0, 0);
  const t = new T.CanvasTexture(canvas);
  if (color) t.colorSpace = T.SRGBColorSpace;
  t.wrapS = t.wrapT = T.RepeatWrapping;
  t.anisotropy = 6;
  return t;
}
function normalMap(w, h, heights, slope) {
  const p = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = y * w + x;
      const dx = (heights[y * w + ((x + 1) % w)] - heights[y * w + ((x + w - 1) % w)]) * slope;
      const dy = (heights[x + w * ((y + 1) % h)] - heights[x + w * ((y + h - 1) % h)]) * slope;
      const q = 127 / Math.sqrt(1 + dx * dx + dy * dy);
      p[i * 4] = 128 - dx * q;
      p[i * 4 + 1] = 128 + dy * q;
      p[i * 4 + 2] = 128 + q;
      p[i * 4 + 3] = 255;
    }
  return map(w, h, p);
}

export function grainLeather() {
  const N = 768,
    noise = field(17),
    warp = field(84);
  const height = new Float32Array(N * N),
    diff = new Uint8ClampedArray(N * N * 4),
    rough = diff.slice();
  for (let j = 0; j < N; j++)
    for (let i = 0; i < N; i++) {
      const u = i / N,
        v = j / N,
        k = i + N * j;
      const a = 128 * u + 0.82 * noise(u * 32, v * 32, 32, 32) + 0.28 * warp(u * 256, v * 256);
      const b = 160 * v + 0.96 * warp(u * 32, v * 32, 32, 32) + 0.22 * noise(u * 256, v * 256);
      let nearest = 5,
        next = 5;
      for (let y = Math.floor(b) - 1; y <= Math.floor(b) + 1; y++)
        for (let x = Math.floor(a) - 1; x <= Math.floor(a) + 1; x++) {
          const dx = x + 0.5 + 0.97 * noise(x, (y + 160) % 160, 128, 256) - a;
          const dy = y + 0.5 + 0.97 * warp(x, (y + 160) % 160, 128, 256) - b;
          const r = dx * dx + dy * dy;
          if (r < nearest) {
            next = nearest;
            nearest = r;
          } else next = Math.min(next, r);
        }
      const ridge = Math.min(1, 3.8 * (Math.sqrt(next) - Math.sqrt(nearest)));
      const fine = warp(u * 512, v * 512) + 0.46 * noise(u * 1024, v * 1024);
      const tint = warp(u * 8, v * 8, 8, 8) + 0.53 * noise(u * 32, v * 32, 32, 32);
      height[k] = 0.65 * ridge + 0.4 * fine - 0.58 * nearest + 0.29 * noise(u * 128, v * 128, 128, 128);
      const tone = 239 + 9 * ridge + 6 * tint + 8 * fine;
      const sheen = 220 + 27 * tint + 26 * fine + 17 * (1 - ridge);
      diff[k * 4] = diff[k * 4 + 1] = diff[k * 4 + 2] = tone;
      diff[k * 4 + 3] = 255;
      rough[k * 4] = rough[k * 4 + 1] = rough[k * 4 + 2] = sheen;
      rough[k * 4 + 3] = 255;
    }
  return {
    map: map(N, N, diff, true),
    normalMap: normalMap(N, N, height, 0.21),
    roughnessMap: map(N, N, rough),
  };
}

// A lathed satin finish follows the narrow ring around the swivel foot.
export function satinSteel() {
  const w = 1024,
    h = 256,
    n = field(408);
  const groove = new Float32Array(w * h),
    tone = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = x + y * w;
      const grain = n(x / 64, y, 16, 256) + 0.36 * n(x / 8, y, 128, 256);
      groove[i] = grain;
      tone[i * 4] = tone[i * 4 + 1] = tone[i * 4 + 2] = 239 + 31 * grain;
      tone[i * 4 + 3] = 255;
    }
  const colour = map(w, h, tone, true),
    normal = normalMap(w, h, groove, 0.105);
  colour.repeat.y = normal.repeat.y = 3;
  return { map: colour, normalMap: normal };
}

export function walnutVeneer() {
  const w = 1536,
    h = 768,
    n = field(48),
    m = field(79);
  const height = new Float32Array(w * h),
    pixels = new Uint8ClampedArray(4 * w * h);
  for (let j = 0; j < h; j++)
    for (let i = 0; i < w; i++) {
      const x = i / w,
        y = j / h,
        p = j * w + i;
      const rake =
        0.012 * n(x * 4, y * 8, 4, 8) +
        0.0023 * m(x * 8, y * 16, 8, 16) +
        0.00044 * n(x * 32, y * 128, 32, 128);
      const v = y + rake;
      const rings =
        11 * n(x * 2, v * 64, 2, 64) + 7 * m(x * 2, v * 128, 2, 128) + 6 * n(4 * x, v * 256, 4, 256);
      const fibres =
        19 * m(16 * x, v * 768, 16, 256) +
        10 * n(64 * x, v * 512, 64, 256) +
        9 * m(128 * x, v * 1024, 128, 256);
      const broad = m(x * 4, v * 16, 4, 16) * 20;
      const pores = Math.max(0, n(x * 256, v * 1024) - 0.245);
      const d = rings + fibres + broad - 58 * pores;
      height[p] = 0.028 * fibres - 1.6 * pores;
      pixels[p * 4] = 141 + d;
      pixels[p * 4 + 1] = 91 + 0.89 * d;
      pixels[p * 4 + 2] = 67 + 0.76 * d;
      pixels[p * 4 + 3] = 255;
    }
  return { map: map(w, h, pixels, true), normalMap: normalMap(w, h, height, 0.068) };
}
