import * as T from "three";
import { openingSide } from "./camera.js";
import { applyVisibility } from "./shading.js";

function measure(group) {
  const box = new T.Box3().setFromObject(group, true);
  const centre = box.getCenter(new T.Vector3());
  group.position.sub(new T.Vector3(centre.x, box.min.y, centre.z));
  const root = new T.Group();
  root.add(group);
  return { root, size: box.getSize(new T.Vector3()) };
}

// Coordinates in metres relative to the centre of the primary product.
// The open side of a chaise and the inside corner need different clearances.
function positions(design, size, piece) {
  const { x, z } = size;
  switch (design.type) {
    case "bed": {
      const offset = Math.max(1.34, 1.02 + piece.x/2);
      return [-offset, offset].map((dx) => [dx, -z/2 + .19 + piece.z/2, 0]);
    }
    case "side":
      return [[(x + piece.x)/2 + .1, .05, 0]];
    case "chair":
      return [[1.04, 1.39, -2.30]];
    case "round": {
      const radius = (Math.max(x,z) + piece.z) / 2 + .01;
      return Array.from({ length: design.seats }, (_, i) => {
        const a = i * Math.PI * 2 / design.seats + Math.PI/4;
        return [radius * Math.sin(a), radius * Math.cos(a), a + Math.PI];
      });
    }
    case "dining": {
      const perSide = design.seats / 2 - 1;
      const seats = [];
      for (const sign of [-1, 1]) {
        seats.push([sign * ((x + piece.z)/2 + .035), 0, -sign * Math.PI/2]);
        for (let i = 0; i < perSide; i++) {
          const step = Math.max(piece.x + .09, x/(perSide + .4));
          seats.push([(i - (perSide - 1)/2) * step, sign * ((z + piece.z)/2 + .025), sign === 1 ? Math.PI : 0]);
        }
      }
      return seats;
    }
    default:
      switch (design.sku) {
        case "P20307PC3":
        case "P20302PC3": return [[0, 1.4, 0]];
        case "P60867PC2": return [[-.57, .87, 0]];
        case "P20301PC3": return [[.15, 1.07, 0]];
        default: return [[0, (z + piece.z)/2 + .36, 0]];
      }
  }
}

export function arrange(k, models, study, shadow, visibility) {
  const { design, companion } = study;
  const furniture = k.group();
  const main = models.main(k);
  const light = visibility && applyVisibility(main, visibility);
  const primary = measure(main);
  furniture.add(primary.root);
  shadow(primary.size, 0, 0, 0, primary.root, light?.ground);
  let closest, companionLight;
  if (companion) {
    const accent = models.accent(k);
    companionLight = light && applyVisibility(accent, light.remaining);
    const piece = measure(accent);
    for (const [x, z, angle] of positions(design, primary.size, piece.size)) {
      const item = piece.root.clone();
      item.position.set(x,0,z);
      item.rotation.y = angle;
      furniture.add(item);
      shadow(piece.size, x, z, angle, item, companionLight?.ground);
      // On a bed the nearer nightstand depends on the opening camera side.
      if (!closest || z > closest.position.z || (z === closest.position.z &&
          (design.type !== "bed" || openingSide(design.sku) > 0))) closest = item;
    }
  }
  const bounds = (obj) => new T.Box3().setFromObject(obj, true);
  return {
    furniture,
    baked: Boolean(light && (!companion || companionLight)),
    frames: {
      room: bounds(furniture),
      primary: bounds(primary.root),
      companion: closest && bounds(closest),
    },
    closest,
    facing: closest?.rotation.y ?? 0,
  };
}
