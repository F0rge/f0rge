import { CHANNEL_SCALES, MAX_SHIFT, edgeMap } from "@/lib/glass-refraction";

const KEEP = ["1 0 0 0 0", "0 1 0 0 0", "0 0 1 0 0"]; // one colour channel per displacement pass
const matrix = (channel: number) => [0, 1, 2].map((row) => (row === channel ? KEEP[row] : "0 0 0 0 0")).join("  ") + "  0 0 0 1 0";

/** The SVG filter the header's glass refracts through (Chromium). use-glass-morph fills its edge map. */
export function RefractionFilter() {
  return <svg width="0" height="0" className="absolute" aria-hidden="true" focusable="false">
    <filter id="dk-refract" x="0" y="0" width="1" height="1" colorInterpolationFilters="sRGB">
      <feImage data-glass-map x="0" y="0" width="100" height="52" preserveAspectRatio="none" result="map" />
      {/* Three passes, red bent a little less and blue a little more: a faint chromatic split at the rim. */}
      {CHANNEL_SCALES.map((k, i) => <feDisplacementMap key={i} in="SourceGraphic" in2="map" scale={(2 * MAX_SHIFT * k).toFixed(2)} xChannelSelector="R" yChannelSelector="G" result={`d${i}`} />)}
      {CHANNEL_SCALES.map((_, i) => <feColorMatrix key={i} in={`d${i}`} type="matrix" values={matrix(i)} result={`c${i}`} />)}
      <feBlend in="c0" in2="c1" mode="screen" result="c01" />
      <feBlend in="c01" in2="c2" mode="screen" />
    </filter>
  </svg>;
}

type Size = { width: number; height: number; radius: number };

/** Rebuilds the edge map for the shape's live size: at most every ~90ms while it morphs, exactly once it rests. */
export function createRefraction(image: SVGFEImageElement) {
  const canvas = document.createElement("canvas");
  let built = { width: 0, height: 0, radius: -1, at: 0 };
  let trailing = 0;
  function build({ width, height, radius }: Size) {
    if (!width || !height) return;
    Object.assign(canvas, { width, height });
    canvas.getContext("2d")?.putImageData(new ImageData(edgeMap(width, height, radius) as Uint8ClampedArray<ArrayBuffer>, width, height), 0, 0);
    image.setAttribute("href", canvas.toDataURL());
    image.setAttribute("width", String(width));
    image.setAttribute("height", String(height));
    built = { width, height, radius, at: performance.now() };
  }
  function sync(size: Size, final = false) {
    const off = Math.abs(size.width - built.width) + Math.abs(size.height - built.height) + Math.abs(size.radius - built.radius);
    if (off && (final || (off > 6 && performance.now() - built.at > 90))) build(size);
    clearTimeout(trailing);
    if (!final) trailing = window.setTimeout(() => sync(size, true), 140);
  }
  return { sync, dispose: () => clearTimeout(trailing) };
}
