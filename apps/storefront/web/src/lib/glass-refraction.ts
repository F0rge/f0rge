// Displacement map for the glass header's refraction (Chromium only; see supportsRefraction in glass-morph.ts).

/** Width of the rim band, in px, where the glass curves and bends what is behind it. The centre stays true. */
export const BEZEL = 20;
/** Strongest sideways pull, in px, near the outer edge. */
export const MAX_SHIFT = 16;
/** Red bent a little less, blue a little more: a faint chromatic split at the rim. */
export const CHANNEL_SCALES = [0.97, 1, 1.03] as const;

/**
 * Displacement 0..1 by distance from the rim, in quarter-pixel steps. After kube.io's "Liquid Glass in the browser":
 * a convex-squircle surface y = (1 - (1 - t)^4)^(1/4); a ray straight down refracts on entry (Snell, n = 1.5) and
 * lands h * tan(θ1 - θ2) inward. That peaks in the outer 1-2px, so it is blended with a smooth (1 - t)^2 falloff
 * to spread the bend across the band: the backdrop near the rim reads magnified and bent instead of smeared.
 */
export function bezelProfile(bezel = BEZEL): number[] {
  const surface = (t: number) => (1 - (1 - t) ** 4) ** 0.25;
  const steps = bezel * 4;
  const snell: number[] = [];
  for (let i = 0; i <= steps; i++) {
    const t = Math.min(Math.max(i / steps, 1e-4), 1 - 1e-4), dt = 1e-3;
    const slope = (surface(Math.min(1, t + dt)) - surface(Math.max(0, t - dt))) / (2 * dt);
    const incidence = Math.atan(slope), refracted = Math.asin(Math.sin(incidence) / 1.5);
    snell.push(bezel * surface(t) * Math.tan(incidence - refracted));
  }
  const max = Math.max(...snell);
  return snell.map((value, i) => (0.35 * value) / max + 0.65 * (1 - i / steps) ** 2);
}

const PROFILE = bezelProfile();

/**
 * RGBA pixels for a W x H rounded rectangle of corner radius R: red/green carry the inward pull along the edge
 * normal (128 = none), blue is neutral, alpha opaque. Feed it to feImage for feDisplacementMap.
 */
export function edgeMap(width: number, height: number, radius: number, profile = PROFILE, bezel = BEZEL): Uint8ClampedArray {
  const data = new Uint8ClampedArray(width * height * 4);
  const r = Math.min(radius, width / 2, height / 2), hx = width / 2 - r, hy = height / 2 - r;
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
    const px = x + 0.5 - width / 2, py = y + 0.5 - height / 2;
    const qx = Math.abs(px) - hx, qy = Math.abs(py) - hy;
    const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
    const dist = r - outside - Math.min(Math.max(qx, qy), 0); // distance in from the edge
    const i = (y * width + x) * 4;
    data[i + 2] = 128;
    data[i + 3] = 255;
    if (dist >= bezel) { data[i] = data[i + 1] = 128; continue; }
    let nx = 0, ny = 0;
    if (qx > 0 && qy > 0) { nx = (Math.sign(px) * qx) / outside; ny = (Math.sign(py) * qy) / outside; }
    else if (qx > qy) nx = Math.sign(px);
    else ny = Math.sign(py);
    const pull = profile[Math.min(profile.length - 1, Math.max(0, Math.round(dist * 4)))];
    data[i] = 128 - 127 * nx * pull;
    data[i + 1] = 128 - 127 * ny * pull;
  }
  return data;
}
