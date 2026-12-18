import * as T from "three";

// Aim through the furniture itself. One box around an L-shaped sofa and its
// table includes a large empty corner, especially from a three-quarter view.
function corners(group) {
  const points = [];
  group.traverse((part) => {
    if (!part.isMesh) return;
    if (!part.geometry.boundingBox) part.geometry.computeBoundingBox();
    const { min, max } = part.geometry.boundingBox;
    for (const x of [min.x, max.x]) for (const y of [min.y, max.y]) for (const z of [min.z, max.z]) {
      points.push(new T.Vector3(x, y, z).applyMatrix4(part.matrixWorld));
    }
  });
  return points;
}

// Fit the two opposing frustum planes on each axis. A corner nearer the
// viewer needs more space than the same point on the far side of the table.
function fit(points, axis, eye, slope) {
  let left = Infinity, right = -Infinity;
  for (const point of points) {
    const centre = point.dot(axis), allowance = point.dot(eye) * slope;
    left = Math.min(left, centre - allowance);
    right = Math.max(right, centre + allowance);
  }
  return { centre: (right + left) / 2, distance: (right - left) / (2 * slope) };
}

export function direction({ yaw, elevation }) {
  return new T.Vector3().setFromSphericalCoords(1, Math.PI / 2 - elevation, yaw);
}

export function viewpoints(design, { furniture, frames, facing, closest }) {
  const { type, sku } = design;
  const dining = type === "dining" || type === "round";
  const bed = type === "bed";
  const sign = Number(sku.slice(1, 6)) % 2 ? 1 : -1;
  const points = { primary: corners(furniture.children[0]), companion: closest && corners(closest) };
  points.room = [...points.primary, ...(points.companion ?? [])];
  for (const item of furniture.children.slice(1)) {
    if (item !== closest) points.room.push(...corners(item));
  }

  // The hero pin should sit on the back of a sectional, not in its empty centre.
  function anchor(piece) {
    const box = frames[piece];
    if (piece === "companion" || sku === "P35067") return box.getCenter(new T.Vector3());
    const at = bed ? [.5, .76, .07] : dining ? [.32, .98, .6] : [.55, .7, .14];
    return box.min.clone()
      .add(box.getSize(new T.Vector3()).multiply(new T.Vector3(...at)));
  }
  const pins = { primary: anchor("primary"), companion: closest && anchor("companion") };

  function preset(view, aspect, close = false) {
    const portrait = aspect < .85;
    const room = view === "room";
    const plan = view === "plan";
    const companion = view === "companion";
    const box = frames[view] ?? frames.room;
    const target = box.getCenter(new T.Vector3());
    if (plan) {
      const size = box.getSize(new T.Vector3());
      return { target, span: Math.max(size.x * 1.32 / aspect, size.z * 1.52, 2.4) };
    }

    // Look into the bend of a corner sofa. Come down closer to the seat for
    // the product views. Tall screens need a higher vantage over low tables.
    let yaw = type === "chair" ? .48 : sign * (dining ? .47 : bed ? .21 : .23);
    let elevation = dining ? .36 : bed ? .19 : .28;
    if (companion) {
      yaw = dining ? facing - 2.15 : type === "chair" ? facing + .65 : bed ? -.32 * sign : .45;
      elevation = dining ? .29 : .4;
    } else if (!room) {
      yaw = type === "chair" ? .7 : -sign * (dining ? .64 : .38);
      elevation = dining ? .56 : bed ? .31 : .39;
    } else if (portrait) {
      yaw *= .63;
      elevation += bed ? .13 : .21;
    }
    const fov = T.MathUtils.clamp(48 / aspect, 39, 65);
    const eye = direction({ yaw, elevation });
    const across = new T.Vector3(eye.z, 0, -eye.x).normalize();
    const up = new T.Vector3().crossVectors(eye, across);
    const vertical = Math.tan(T.MathUtils.degToRad(fov / 2));
    const x = fit(points[view], across, eye, vertical * aspect * (portrait ? .89 : .84));
    const y = fit(points[view], up, eye, vertical * (room ? .69 : .73));
    target.addScaledVector(across, x.centre - target.dot(across));
    target.addScaledVector(up, y.centre - target.dot(up));
    let distance = Math.max(x.distance, y.distance) - target.dot(eye);
    if (room) {
      // Leave space above the setting for the architecture. Reserve a little
      // more breathing room for compact arrangements and the near table.
      const compact = box.max.x - box.min.x < 3.2;
      distance *= portrait ? 1.03 : compact ? 1.24 : dining ? 1.21 : 1.13;
      target.addScaledVector(up, distance * vertical * (portrait ? .015 : .12));
    }
    if (close) {
      const size = box.getSize(new T.Vector3());
      const at = companion ? [.67, .69, .65] : bed ? [.33, .71, .105]
        : dining ? [.73, .93, .73] : [.24, .65, .25];
      target.copy(box.min).add(size.multiply(new T.Vector3(...at)));
      distance = companion ? .68 : bed ? 1.24 : dining ? 1.08 : 1.4;
      if (!companion && sku === "P20331PC6") {
        // The console between the two reclining sections has inset cup wells.
        target.set(.565, .53, -.62);
        yaw = -.48;
        elevation = .66;
        distance = .93;
      }
      if (!companion && sku === "P20307PC3") {
        target.z += .41;
        target.y -= .06;
        distance = 1.68;
      }
      if (dining && !companion) {
        // Aim at the joint between top and base rather than the centrepiece.
        const joint = {
          P35067: [0, .365, 0],
          P61399: [.31, .68, .21],
          P61601: [.05, .6, .18],
          P62721PC2: [.99, .66, .32],
          P62698PC2: [1, .67, .26],
          P62699PC3: [.07, .64, .48],
        }[sku];
        if (joint) {
          target.set(...joint);
          yaw = sku === "P61601" ? .04 : .63;
          elevation = sku === "P35067" ? .2 : .26;
          distance = sku === "P35067" ? .71 : 1.03;
        }
      }
      distance *= Math.max(1, .82 / aspect);
    }
    return { target, yaw, elevation, distance, fov };
  }
  return { pins, preset };
}
