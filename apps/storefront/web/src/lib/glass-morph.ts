// Pure maths for the glass header (components/glass-header): bar-to-pill progress, the shape's size, engine check.

/** Pixels of scroll, after the header sticks, over which the bar becomes the pill. */
export const MORPH_DISTANCE = 100;
/** A progress jump larger than this (hash link, Home/End, fast fling) glides instead of snapping. */
export const GLIDE_THRESHOLD = 0.3;
export const GLIDE_MS = 320;

/** 0 = full-width bar, 1 = floating pill. Reduced motion switches at the halfway point with no in-between. */
export function morphProgress(scrollY: number, stickAt: number, reduced: boolean, distance = MORPH_DISTANCE): number {
  const past = scrollY - stickAt;
  if (reduced) return past > distance / 2 ? 1 : 0;
  return Math.min(1, Math.max(0, past / distance));
}

export const easeOutCubic = (k: number) => 1 - (1 - k) ** 3;

export type PillGeometry = { viewport: number; pillWidth: number; barHeight: number; pillHeight: number };

/** The glass shape's rounded size at progress p, mirroring the CSS in glass.css (no layout read needed). */
export function shapeSize(p: number, g: PillGeometry) {
  return {
    width: Math.round(g.pillWidth + (1 - p) * (g.viewport - g.pillWidth)),
    height: Math.round(g.barHeight - p * (g.barHeight - g.pillHeight)),
    radius: Math.round((p * g.pillHeight) / 2),
  };
}

/**
 * Chromium draws SVG filters inside backdrop-filter; Safari (so every iOS browser) and Firefox parse url() there
 * but draw nothing, so `@supports` alone cannot tell. They get the frosted glass instead.
 * ponytail: engine check by necessity; drop it once WebKit and Gecko render url() backdrop filters.
 */
export function supportsRefraction(userAgent: string, supportsUrlBackdrop: boolean): boolean {
  return supportsUrlBackdrop && /Chrome\/|Chromium\//.test(userAgent) && !/CriOS|FxiOS|EdgiOS/.test(userAgent);
}
