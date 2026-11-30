import { describe, expect, it } from "vitest";
import { easeOutCubic, morphProgress, shapeSize, supportsRefraction } from "./glass-morph";
import { BEZEL, bezelProfile, edgeMap } from "./glass-refraction";

describe("morphProgress", () => {
  it("stays a bar until the header sticks, then tracks 100px of scroll", () => {
    expect(morphProgress(0, 44, false)).toBe(0);
    expect(morphProgress(44, 44, false)).toBe(0);
    expect(morphProgress(94, 44, false)).toBe(0.5);
    expect(morphProgress(144, 44, false)).toBe(1);
    expect(morphProgress(5000, 44, false)).toBe(1);
  });
  it("switches at the halfway point with reduced motion", () => {
    expect(morphProgress(94, 44, true)).toBe(0);
    expect(morphProgress(95, 44, true)).toBe(1);
  });
});

it("eases out from 0 to 1", () => {
  expect(easeOutCubic(0)).toBe(0);
  expect(easeOutCubic(1)).toBe(1);
  expect(easeOutCubic(0.5)).toBeGreaterThan(0.5);
});

it("sizes the shape from the full-width bar to the rounded pill", () => {
  const g = { viewport: 390, pillWidth: 358, barHeight: 60, pillHeight: 52 };
  expect(shapeSize(0, g)).toEqual({ width: 390, height: 60, radius: 0 });
  expect(shapeSize(1, g)).toEqual({ width: 358, height: 52, radius: 26 });
  expect(shapeSize(0.5, g)).toEqual({ width: 374, height: 56, radius: 13 });
});

describe("supportsRefraction", () => {
  const chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
  it("is on for Chromium that accepts url() backdrop filters", () => {
    expect(supportsRefraction(chrome, true)).toBe(true);
    expect(supportsRefraction(`${chrome} Edg/131.0.0.0`, true)).toBe(true);
    expect(supportsRefraction(chrome, false)).toBe(false);
  });
  it("is off for Safari, Firefox and every iOS browser even when @supports says yes", () => {
    expect(supportsRefraction("Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15", true)).toBe(false);
    expect(supportsRefraction("Mozilla/5.0 (Macintosh; rv:133.0) Gecko/20100101 Firefox/133.0", true)).toBe(false);
    expect(supportsRefraction("Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/131.0 Mobile/15E148 Safari/604.1", true)).toBe(false);
  });
});

describe("refraction map", () => {
  it("pulls hardest at the rim and fades to nothing at the band's inner edge", () => {
    const profile = bezelProfile();
    expect(profile).toHaveLength(BEZEL * 4 + 1);
    const peak = profile.indexOf(Math.max(...profile));
    expect(peak).toBeLessThan(profile.length / 4);
    expect(profile[0]).toBeGreaterThan(0.65);
    expect(profile.at(-1)).toBeLessThan(0.05);
  });
  // feDisplacementMap samples the backdrop at (x + k(R - .5), y + k(G - .5)): each edge samples from further in.
  it("leaves the centre neutral and makes each edge sample from further in along its normal", () => {
    const [w, h] = [120, 52];
    const map = edgeMap(w, h, 26);
    const at = (x: number, y: number) => Array.from(map.slice((y * w + x) * 4, (y * w + x) * 4 + 4));
    expect(at(60, 26)).toEqual([128, 128, 128, 255]); // centre
    expect(at(60, 0)[1]).toBeGreaterThan(128); // top edge samples from below
    expect(at(60, 0)[0]).toBe(128);
    expect(at(60, h - 1)[1]).toBeLessThan(128); // bottom edge samples from above
    expect(at(0, 26)[0]).toBeGreaterThan(128); // left end samples from the right
    expect(at(w - 1, 26)[0]).toBeLessThan(128);
  });
  it("handles a square bar (radius 0) without NaN", () => {
    const map = edgeMap(40, 30, 0);
    expect(map.every((v) => Number.isFinite(v))).toBe(true);
    expect(map[3]).toBe(255);
  });
});
