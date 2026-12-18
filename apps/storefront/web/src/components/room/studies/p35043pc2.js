import * as T from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import { finishChair, glassTop, shaded, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";

const { PI, sin, cos, abs } = Math;

// P35043PC2. The two half cylinders open towards the ends of the table.
// The cut edges show the green tint much more strongly than the faces.
export function main(k) {
  const table = k.group();
  const glass = k.mat("glass", "#e7f3f1");
  const edge = glassTop(k, table, glass, 2.4, 1.1, .75, .015, .019).clone();
  edge.vertexColors = false;
  edge.color.set("#336f62");
  edge.metalness = .24;
  const panel = k.mat("glass", "#91c5b7");
  panel.opacity = .29;
  const gasket = k.mat("glass", "#8ba69b");
  gasket.opacity = .46;

  const curve = new T.CylinderGeometry(.39, .39, .733, 96, 1, true, 0, PI);
  const lip = new T.Shape();
  lip.absarc(0, 0, .3952, -PI / 2, PI / 2, false);
  lip.absarc(0, 0, .3848, PI / 2, -PI / 2, true);
  lip.closePath();
  const rim = new T.ExtrudeGeometry(lip, {
    depth: .0005, bevelThickness: .0008, bevelSize: .0008, bevelSegments: 2, curveSegments: 48,
  }).rotateX(-PI / 2);

  for (const sign of [-1, 1]) {
    const base = k.group(table);
    base.position.x = sign * .922;
    base.rotation.y = sign > 0 ? PI : 0;
    for (const r of [.384, .396]) {
      k.mesh(base, panel, curve, [0, .3675, 0]).scale.set(r / .39, 1, r / .39);
    }
    const fittings = k.group();
    for (const y of [.0008, .7337]) k.mesh(fittings, edge, rim, [0, y, 0]);
    for (const z of [-.39, .39]) {
      k.box(fittings, edge, [.002, .732, .012], [0, .3675, z], .0008);
    }
    // Clear setting pads seat the glass at the crown and each return.
    for (const angle of [-1.4, 0, 1.4]) {
      k.cylinder(fittings, gasket, .013, .012, .002, [.39 * cos(angle), .734, .39 * sin(angle)], 16);
    }
    base.add(finishChair(k, fittings));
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
  const geo = new T.BoxGeometry(2, 2, 2, ...(rake ? [104, 12, 4] : [48, 4, 3]));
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
    const n = geo.attributes.normal;
    geo.attributes.uv.setXY(i, n.getX(i) ? d : u, n.getY(i) ? d : low + half + y);
    const level = low + half + cy + (y - cy) * scale;
    const loft = rake ? .009 * (1 - (y / half) ** 2) * Math.max(0, d / thickness * 2) : 0;
    p.setXYZ(i, ...wrap(u, level, radius - cd - (d - cd) * scale - loft, rake));
  }
  return smoothNormals(geo);
}

// P61625 Casablanca. Chair measurements are estimated from the catalogue views.
export function accent(k) {
  const chair = k.group();
  const hide = k.mat("leather", "#a5958a");
  const seam = k.mat("leather", "#786354");
  const chrome = k.mat("chrome", "#f7f6f4");
  chrome.metalness = .86;
  chrome.envMapIntensity = 1.55;
  const shell = strip(.6, .05, .02, limits, .25, .156);
  shaded(k, chair, hide, shell, p => .995 - .24 * (1 - T.MathUtils.smoothstep(p.y, .31, .55))
    - .15 * Math.exp(-(((p.y - .53) / .021) ** 2)));
  // Circular at the back to nest inside the shell, squarer at the front.
  const seat = new T.Shape();
  seat.absarc(0, 0, .206, 0, PI, false);
  seat.lineTo(-.206, -.145);
  seat.bezierCurveTo(-.206, -.242, -.157, -.266, 0, -.266);
  seat.bezierCurveTo(.157, -.266, .206, -.242, .206, -.145);
  seat.closePath();
  const cushion = new T.ExtrudeGeometry(seat, {
    depth: .037, bevelSize: .027, bevelThickness: .027, bevelSegments: 5, curveSegments: 16,
  }).rotateX(-PI / 2);
  const { position, uv } = cushion.attributes;
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), y = position.getY(i), z = position.getZ(i);
    uv.setXY(i, x, z + y * .35);
  }
  shaded(k, chair, hide, smoothNormals(cushion), p => .98 - .25 * T.MathUtils.smoothstep(-p.z, .04, .235)
    - .17 * (1 - T.MathUtils.smoothstep(p.y, -.027, .036)), [0, .406, 0]);
  // Offset the actual cushion profile by its bevel so the seam hugs both corners.
  const trim = seat.curves.slice(2, 4).flatMap((curve, j) =>
    curve.getPoints(12).slice(j).map((point, i) => {
      const t = curve.getTangent((i + j) / 12);
      return [point.x + .027 * t.y, .441, -point.y + .027 * t.x];
    }),
  );
  k.pipe(chair, seam, trim, .0016);
  topstitch(k, chair, seam, trim.map(([x, y, z]) => [x, y - .005, z]), .00058);
  const outline = Array.from({ length: 49 }, (_, i) => {
    const u = .6 * sin((i / 48 - .5) * PI);
    return wrap(u, limits(u)[1] - .002, .264, .156);
  });
  k.pipe(chair, seam, outline, .0024);
  const hem = Array.from({ length: 49 }, (_, i) => {
    const u = .6 * sin((i / 48 - .5) * PI);
    return wrap(u, limits(u)[0] + .003, .266, .156);
  });
  k.pipe(chair, seam, hem, .002);

  // Paired lines of quilting follow the leather, clipped to its rolled edges.
  const stitches = [];
  const bands = [], pattern = [], faces = [];
  for (const level of [.235, .3, .384, .481, .541, .692, .759]) {
    for (const delta of [0, .014]) {
      let run = [], previous;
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
          // Ease a narrow roll of hide between the two runs of thread.
          // Sink its edges back into the cover, tapering at each end.
          if (delta || y + .014 >= high) continue;
          const start = bands.length / 3;
          const rise = .0026 * T.MathUtils.smoothstep(Math.min(y - low, high - y - .014), 0, .03);
          for (const dy of [0, .007, .014]) {
            const turn = Math.max(0, .02 - Math.min(y + dy - low, high - y - dy));
            const r = .2544 + Math.sqrt(.02 ** 2 - turn ** 2) + (dy === .007 ? rise : 0);
            bands.push(...wrap(u, y + dy, r, .156));
            pattern.push(u, y + dy);
          }
          if (previous === i - 1) {
            for (const a of [start, start + 1]) faces.push(a - 3, a - 2, a, a, a - 2, a + 1);
          }
          previous = i;
        } else if (run.length) {
          if (run.length > 2) stitches.push(new T.TubeGeometry(new T.CatmullRomCurve3(run), run.length, .00095, 3));
          run = [];
        }
      }
    }
  }
  const quilting = new T.BufferGeometry();
  quilting.setAttribute("position", new T.Float32BufferAttribute(bands, 3));
  quilting.setAttribute("uv", new T.Float32BufferAttribute(pattern, 2));
  quilting.setIndex(faces);
  quilting.computeVertexNormals();
  shaded(k, chair, hide, quilting, (p, i) => (i % 3 === 1 ? 1 : .68)
    - .24 * (1 - T.MathUtils.smoothstep(p.y, .31, .55)));
  k.mesh(chair, k.mat("matte", "#b39b84"), mergeGeometries(stitches));

  const waist = (u) => {
    const h = .016 - .011 * T.MathUtils.smoothstep(abs(u), .39, .505);
    return [.53 - h, .53 + h];
  };
  k.mesh(chair, chrome, strip(.54, .011, .0018, waist, .28), [0, 0, 0]);
  k.mesh(chair, chrome, strip(.54, .024, .002, () => [0, .014], .278), [0, 0, 0]);
  for (const side of [-1, 1]) {
    k.box(chair, chrome, [.023, .535, .014], [side * .278, .2675, .15], .002);
    const welt = [0, .2, .4, .6, .8, 1].map((s) => {
      const [low, high] = limits(.218);
      const y = .46 + (high - .477) * s;
      const loft = .009 * (1 - ((2 * y - low - high) / (high - low)) ** 2);
      return wrap(side * .218, y, .225 - loft, .156);
    });
    k.box(chair, chrome, [.026, .022, .018], [side * .278, .021, .15], .0015);
    k.pipe(chair, seam, welt, .0015);
  }
  k.box(chair, chrome, [.026, .535, .014], [0, .2675, -.282], .002);
  return finishChair(k, chair);
}
