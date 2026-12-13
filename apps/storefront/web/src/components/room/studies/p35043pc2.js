import * as T from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";

const { PI, sin, cos, abs } = Math;

// P35043PC2. The two half cylinders open towards the ends of the table.
// The cut edges show the green tint much more strongly than the faces.
export function main(k) {
  const table = k.group();
  const glass = k.mat("glass", "#e7f3f1");
  // Both faces of each pane contribute to the visible tint.
  glass.opacity = .165;
  const edge = k.mat("ceramic", "#184c35");
  edge.roughness = .095;
  k.box(table, glass, [2.4, .015, 1.1], [0, .7425, 0], .002);

  const curve = new T.CylinderGeometry(.39, .39, .735, 96, 1, true, 0, PI);
  const lip = new T.Shape();
  lip.absarc(0, 0, .396, -PI / 2, PI / 2, false);
  lip.absarc(0, 0, .384, PI / 2, -PI / 2, true);
  lip.closePath();
  const rim = new T.ExtrudeGeometry(lip, {
    depth: .0018, bevelEnabled: false, curveSegments: 48,
  }).rotateX(-PI / 2);

  for (const sign of [-1, 1]) {
    k.box(table, edge, [2.397, .011, .001], [0, .7425, sign * .5495], .00035);
    k.box(table, edge, [.001, .011, 1.098], [sign * 1.1995, .7425, 0], .00035);
    const base = k.group(table);
    base.position.x = sign * .922;
    base.rotation.y = sign > 0 ? PI : 0;
    for (const r of [.384, .396]) {
      k.mesh(base, glass, curve, [0, .3675, 0]).scale.set(r / .39, 1, r / .39);
    }
    for (const y of [0, .7332]) k.mesh(base, edge, rim, [0, y, 0]);
    for (const z of [-.39, .39]) {
      k.box(base, edge, [.002, .732, .012], [0, .3675, z], .0008);
    }
  }
  return table;
}

// Unroll the back and arms onto one continuous panel. Beyond the semicircle
// each arm runs straight towards the front, tangent to the circular back.
function wrap(u, y, radius, rake = 0) {
  const a = T.MathUtils.clamp(u / .25, -PI / 2, PI / 2);
  const reach = Math.max(0, abs(u) - .25 * PI / 2);
  return [radius * sin(a), y, reach - radius * cos(a) - rake * (y - .53) * cos(a) ** 2];
}

function limits(u) {
  const rise = .5 + .5 * cos(PI * u / .6);
  const tip = .098 - Math.sqrt(Math.max(0, .098 ** 2 - Math.max(0, abs(u) - .502) ** 2));
  return [.378 - .128 * rise + tip, .681 + .162 * rise - tip];
}

// Bend a subdivided strip, rounding its long edges to catch highlights.
function strip(length, thickness, round, bounds, radius, rake = 0) {
  // The straight-sided metal rails need fewer cross-sections than the shell.
  const geo = new T.BoxGeometry(2, 2, 2, ...(rake ? [80, 8, 4] : [60, 4, 3]));
  const p = geo.attributes.position;
  for (let i = 0; i < p.count; i++) {
    const u = length * sin(PI * p.getX(i) / 2);
    const [low, high] = bounds(u);
    const half = (high - low) / 2;
    const y = half * sin(PI * p.getY(i) / 2);
    const d = thickness * .5 * p.getZ(i);
    const cy = T.MathUtils.clamp(y, round - half, half - round);
    const cd = T.MathUtils.clamp(d, round - thickness / 2, thickness / 2 - round);
    const scale = round / Math.max(round, Math.hypot(y - cy, d - cd));
    p.setXYZ(i, ...wrap(u, low + half + cy + (y - cy) * scale, radius - cd - (d - cd) * scale, rake));
  }
  geo.computeVertexNormals();
  return geo;
}

// P61625 Casablanca. Chair measurements are estimated from the catalogue views.
export function accent(k) {
  const chair = k.group();
  const hide = k.mat("leather", "#a5958a");
  const seam = k.mat("leather", "#897569");
  const chrome = k.mat("chrome", "#f7f6f4");
  chrome.metalness = .86;
  chrome.envMapIntensity = 1.55;
  k.mesh(chair, hide, strip(.6, .05, .02, limits, .25, .156), [0, 0, 0]);
  // Circular at the back to nest inside the shell, squarer at the front.
  const seat = new T.Shape();
  seat.absarc(0, 0, .206, 0, PI, false);
  seat.lineTo(-.206, -.145);
  seat.bezierCurveTo(-.206, -.242, -.157, -.266, 0, -.266);
  seat.bezierCurveTo(.157, -.266, .206, -.242, .206, -.145);
  seat.closePath();
  const cushion = new T.ExtrudeGeometry(seat, {
    depth: .037, bevelSize: .027, bevelThickness: .027, bevelSegments: 6, curveSegments: 16,
  }).rotateX(-PI / 2);
  k.mesh(chair, hide, cushion, [0, .406, 0]);
  // Offset the actual cushion profile by its bevel so the seam hugs both corners.
  const trim = seat.curves.slice(2, 4).flatMap((curve, j) =>
    curve.getPoints(12).slice(j).map((point, i) => {
      const t = curve.getTangent((i + j) / 12);
      return [point.x + .027 * t.y, .441, -point.y + .027 * t.x];
    }),
  );
  k.pipe(chair, seam, trim, .0016);
  const outline = Array.from({ length: 49 }, (_, i) => {
    const u = .6 * sin((i / 48 - .5) * PI);
    return wrap(u, limits(u)[1] - .002, .264, .156);
  });
  k.pipe(chair, seam, outline, .0031);

  // Paired lines of quilting follow the leather, clipped to its rolled edges.
  const stitches = [];
  for (const level of [.235, .3, .384, .481, .541, .692, .759]) {
    for (const delta of [0, .014]) {
      let run = [];
      for (let i = -96; i <= 97; i++) {
        const u = .6 * i / 96;
        const [low, high] = limits(u);
        // The side arches peak just behind the straight part of each arm.
        const wave = .115 * cos(17.5 * u) - .85 * Math.max(0, abs(u) - .39);
        const y = level + delta + wave;
        if (i <= 96 && low < y && y < high) {
          const roll = Math.max(0, .02 - Math.min(y - low, high - y));
          const radius = .255 + Math.sqrt(.02 ** 2 - roll ** 2);
          run.push(new T.Vector3(...wrap(u, y, radius, .156)));
        } else if (run.length) {
          if (run.length > 2) stitches.push(new T.TubeGeometry(new T.CatmullRomCurve3(run), Math.ceil(run.length * .8), .00125, 4));
          run = [];
        }
      }
    }
  }
  k.mesh(chair, k.mat("matte", "#b39b84"), mergeGeometries(stitches), [0, 0, 0]);

  const waist = (u) => {
    const h = .016 - .011 * T.MathUtils.smoothstep(abs(u), .39, .505);
    return [.53 - h, .53 + h];
  };
  k.mesh(chair, chrome, strip(.54, .011, .0018, waist, .28), [0, 0, 0]);
  k.mesh(chair, chrome, strip(.54, .024, .002, () => [0, .014], .278), [0, 0, 0]);
  for (const side of [-1, 1]) {
    k.box(chair, chrome, [.023, .535, .014], [side * .278, .2675, .15], .002);
    const welt = [0, .2, .4, .6, .8, 1].map((s) => wrap(side * .218, .46 + .33 * s, .225, .156));
    k.pipe(chair, seam, welt, .0015);
  }
  k.box(chair, chrome, [.026, .535, .014], [0, .2675, -.282], .002);
  return chair;
}
