import * as T from "three";
import { surface } from "./surfaces.js";

// Roughness, metalness, reflected light and the shared surface tile.
const finish = {
  fabric: [.83, 0, 1, "fabric"], linen: [.85, 0, 1, "linen"], velvet: [.72, 0, 1, "velvet"],
  leather: [.51, 0, 1, "leather"], wood: [.43, 0, 1, "wood"], marble: [.19, 0, 1.12, "marble"],
  stone: [.87, 0, 1, "stone"], ceramic: [.25, 0, 1, "ceramic"], matte: [.77, 0, 1],
  metal: [.26, .91, 1.12, "metal"], brass: [.205, .91, 1.14, "metal"],
  chrome: [.088, .98, 1.18], mirror: [.055, 1, 1.24],
};

export function materials() {
  const textures = new Map();
  const paints = new Map();
  return (kind, color) => {
    const key = kind + color;
    if (paints.has(key)) return paints.get(key);
    let paint;
    if (kind === "glass") {
      // Both sides contribute tint. Bias clear panes toward the reflected
      // room to avoid a milky diffuse layer without a transmission pass.
      const tint = new T.Color(color);
      const smoked = tint.g < .22;
      paint = new T.MeshPhysicalMaterial({
        color: tint, transparent: true, opacity: smoked ? .58 : .11,
        depthWrite: false, side: T.DoubleSide, roughness: .036, metalness: smoked ? .1 : .65,
        clearcoat: 1, clearcoatRoughness: .045, envMapIntensity: 1.3,
      });
    } else {
      const [roughness, metalness, envMapIntensity, tile] = finish[kind];
      if (tile && !textures.has(tile)) textures.set(tile, surface(tile));
      const spec = { color, metalness, roughness, envMapIntensity, ...textures.get(tile) };
      if (kind === "velvet" || kind === "fabric" || kind === "linen") {
        paint = new T.MeshPhysicalMaterial({
          ...spec, sheen: kind === "velvet" ? .76 : kind === "fabric" ? .31 : .16,
          sheenRoughness: kind === "velvet" ? .51 : .69,
          sheenColor: new T.Color(color).lerp(new T.Color(0xffffff), .23),
        });
      } else if (kind === "leather") {
        paint = new T.MeshPhysicalMaterial({
          ...spec, roughnessMap: spec.map, clearcoat: .18, clearcoatRoughness: .4,
        });
      } else {
        paint = new T.MeshStandardMaterial(spec);
      }
    }
    // Cool the silver polish as in the Delphine room. Gold plating and
    // tinted glass edging use the same gloss with their own colour.
    if (kind === "chrome" && Math.min(paint.color.r, paint.color.g, paint.color.b) > .56) {
      paint.color.multiply(new T.Color("#ccd9ee"));
    }
    paint.name = kind;
    paints.set(key, paint);
    return paint;
  };
}
