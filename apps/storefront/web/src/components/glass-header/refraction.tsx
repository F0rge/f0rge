import { MAX_SHIFT, edgeMap } from "@/lib/glass-refraction";

/**
 * The SVG filter the header's glass refracts through (Chromium). use-glass-morph fills its edge map.
 * One displacement pass: the mockup's three-pass chromatic split cost a frame at the 95th percentile in software rendering.
 */
export function RefractionFilter() {
  return <svg width="0" height="0" className="absolute" aria-hidden="true" focusable="false">
    <filter id="dk-refract" x="0" y="0" width="1" height="1" colorInterpolationFilters="sRGB">
      <feImage data-glass-map x="0" y="0" width="100" height="52" preserveAspectRatio="none" result="map" />
      <feDisplacementMap in="SourceGraphic" in2="map" scale={2 * MAX_SHIFT} xChannelSelector="R" yChannelSelector="G" />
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
