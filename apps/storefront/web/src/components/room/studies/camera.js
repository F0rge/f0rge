import * as T from "three";

// Yaw, elevation and space around the fitted frame. Look down through
// glass, across a metal edge and into the open side of a chaise.
const opening = {
  P35043PC2: [.54, .41, 1.13],
  P35067: [.33, .28, 1.02],
  P61399: [.58, .32, 1.14],
  P61601: [.32, .33, 1.14],
  P61602: [-.58, .34, 1.13],
  P62721PC2: [.38, .32, 1.12],
  P62698PC2: [-.5, .41, 1.14],
  P62699PC3: [.63, .39, 1.13],
  P36410PC2: [-.28, .23, 1.12],
  P62687PC4: [.23, .2, 1.07],
  P62686PC4: [-.16, .19, 1.04],
  P20301PC3: [.35, .29, 1.06],
  P60867PC2: [.35, .36, 1.08],
  P20307PC3: [.16, .31, 1.09],
  P20302PC3: [-.35, .24, 1.08],
  P20328: [-.32, .26, 1.17],
  P20326: [-.22, .31, 1.13],
  P20327: [.3, .24, 1.03],
  P20329: [.37, .31, 1.16],
  P20331PC6: [.55, .4, 1.07],
};

// Model-space focal points in metres. Centre the hub, rolled stone
// lip, fluted seat or console instead of aiming into empty space.
const details = {
  P35067: [0, .365, 0, .63, .2, .71],
  P61399: [.31, .68, .21, .63, .26, 1.03],
  P61601: [.05, .6, .18, .04, .26, 1.03],
  P62721PC2: [.99, .66, .32, .53, .43, .95],
  P62698PC2: [1, .67, .26, .63, .41, 1.03],
  P62699PC3: [.07, .64, .48, .63, .35, 1.03],
  P20331PC6: [.565, .53, -.62, -.48, .66, .93],
  P60867PC2: [-.6, .39, -.13, -.64, .56, 1.26],
  P20302PC3: [.19, .56, -.72, .6, .39, 1.35],
  P20307PC3: [-1.22, .52, .31, .44, .44, 1.52],
  P20329: [.55, .49, .08, .73, .45, 1.24],
  P20327: [-.6, .49, .09, -.61, .38, 1.29],
};

export function openingSide(sku) {
  return Math.sign(opening[sku][0]);
}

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
  const [angle, rise, margin] = opening[sku];
  const sign = Math.sign(angle);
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
    let yaw = angle, elevation = rise;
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
      distance *= portrait ? 1.03 : margin;
      target.addScaledVector(up, distance * vertical * (portrait ? .015 : .12));
    }
    if (close) {
      const size = box.getSize(new T.Vector3());
      const at = companion ? [.67, .69, .65] : bed ? [.33, .60, .142]
        : dining ? [.73, .93, .73] : [.24, .65, .25];
      target.copy(box.min).add(size.multiply(new T.Vector3(...at)));
      distance = companion ? .68 : bed ? 1.28 : dining ? 1.08 : 1.4;
      if (bed && !companion) {
        yaw = -sign * .42;
        elevation = .24;
      }

      const closeUp = details[sku];
      if (!companion && closeUp) {
        const [x, y, z, turn, tilt, range] = closeUp;
        target.set(x, y, z);
        yaw = turn;
        elevation = tilt;
        distance = range;
      }
      if (companion && type === "chair") {
        target.copy(box.getCenter(new T.Vector3())).setY(.53);
        distance = 1.04;
      }
      distance *= Math.max(1, .82 / aspect);
    }
    return { target, yaw, elevation, distance, fov };
  }
  return { pins, preset };
}
