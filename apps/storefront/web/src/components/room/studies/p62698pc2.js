import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";
import { finishChair, shaded, topstitch } from "./dining.js";
import { smoothNormals } from "./kit.js";

// Profile in plan with a polished eased edge, standing on the XZ plane.
function solid(shape, height, bevel) {
  const geo = new T.ExtrudeGeometry(shape, {
    depth: height - 2 * bevel, bevelThickness: bevel, bevelSize: bevel,
    bevelSegments: 4, curveSegments: 16,
  });
  geo.rotateX(-Math.PI / 2).translate(0, bevel, 0);
  geo.deleteAttribute("normal");
  const surface = mergeVertices(geo);
  return smoothNormals(surface);
}

// P62698PC2 Hamilton. The slim stone has a slight bow on all four sides.
export function main(k) {
  const table = k.group();
  const stone = k.mat("marble", "#fff9ee");
  const gold = k.mat("brass", "#dbb56a");
  const slab = new T.Shape();
  slab.moveTo(-1.128, .571);
  for (const s of [1, -1]) {
    slab.bezierCurveTo(-.52*s, .60633*s, .52*s, .60633*s, 1.128*s, .571*s);
    slab.bezierCurveTo(1.224*s, .565*s, 1.261*s, .531*s, 1.274*s, .437*s);
    slab.bezierCurveTo(1.30533*s, .204*s, 1.30533*s, -.204*s, 1.274*s, -.437*s);
    slab.bezierCurveTo(1.261*s, -.531*s, 1.224*s, -.565*s, 1.128*s, -.571*s);
  }
  const top = solid(slab, .017, .0025);
  // Carry veins over the rolled lip and down the cut edge.
  const { position, uv } = top.attributes;
  for (let i = 0; i < uv.count; i++) {
    const x = position.getX(i), z = position.getZ(i), y = position.getY(i);
    uv.setXY(i, x * .307 + z * .063 + .5, x * .051 - z * .48 + y + .5);
  }
  shaded(k, table, stone, top, p => .64 + .36 * T.MathUtils.smoothstep(p.y, .002, .017), [0, .743, 0]);
  // An inset support follows the bow of the stone, exposing the polished lip.
  const liner = new T.ExtrudeGeometry(slab, {
    depth: .006, bevelThickness: .0015, bevelSize: .0015, bevelSegments: 2, curveSegments: 12,
  }).rotateX(-Math.PI / 2).scale(.971, 1, .957);
  k.mesh(table, k.mat("metal", "#73624a"), liner, [0, .7355, 0]);

  // The gold blades have a fuller curved outside and a shallow inside face.
  const profile = new T.Shape();
  profile.moveTo(-.006, -.238);
  profile.bezierCurveTo(.109, -.154, .109, .154, -.006, .238);
  profile.quadraticCurveTo(-.023, .25, -.026, .228);
  profile.bezierCurveTo(-.062, .067, -.062, -.067, -.026, -.228);
  profile.quadraticCurveTo(-.023, -.25, -.006, -.238);
  const blade = solid(profile, .714, .004);
  const foot = new T.ExtrudeGeometry(profile, { depth: .007, bevelEnabled: false, curveSegments: 12 })
    .rotateX(-Math.PI / 2).scale(.89, 1, .978);
  const collar = solid(profile, .011, .0015).scale(1.065, 1, 1.022);
  const polished = k.mat("chrome", "#ddb464");
  const grain = blade.attributes.uv, p = blade.attributes.position;
  for (let i = 0; i < p.count; i++) {
    grain.setXY(i, p.getY(i), p.getZ(i) + p.getX(i) * .37);
  }
  for (const [x, yaw] of [[-1.026, Math.PI + .36], [0, .21], [1.026, -.36]]) {
    k.mesh(table, k.mat("matte", "#53402c"), foot, [x, 0, 0]).rotation.y = yaw;
    k.mesh(table, gold, blade, [x, .016, 0]).rotation.y = yaw;
    for (const y of [.006, .729]) {
      k.mesh(table, polished, collar, [x, y, 0]).rotation.y = yaw;
    }
  }
  return finishChair(k, table);
}

function rounded(n) {
  return Math.sign(n) * Math.abs(n) ** .68;
}

// Both upholstered parts use a rounded section along a curved axis.
// Densely spaced rings near the poles let the arms finish with a soft roll.
function cushion(form, rings) {
  const geo = new T.SphereGeometry(1, 32, rings);
  const { position, uv } = geo.attributes;
  for (let i = 0; i < position.count; i++) {
    const t = position.getY(i);
    const angle = 2 * Math.PI * uv.getX(i);
    const width = Math.max(0, 1 - t ** 16) ** .45;
    position.setXYZ(i, ...form(t, width * rounded(Math.cos(angle)), width * rounded(Math.sin(angle))));
    if (form === shell) uv.setXY(i, uv.getX(i) * .68, t * .57);
    else uv.setXY(i, position.getX(i), position.getZ(i) - .16 * position.getY(i));
  }
  return smoothNormals(geo);
}

function shell(t, vertical, inward) {
  const angle = 1.86 * t;
  const dart = Math.exp(-(((Math.abs(t) - .435) / .037) ** 2));
  inward *= 1 - .084 * dart;
  const x = (.26091 + .005 * vertical - .039 * inward) * Math.sin(angle);
  const y = .575 + (.145 - .074 * t * t) * vertical;
  const z = .029 - (.2283 + .009 * vertical - .038 * inward) * Math.cos(angle) + .125 * t ** 4;
  return [x, y, z];
}

function seat(t, across, height) {
  const crown = .012 * (1 - t * t) * (1 - across * across);
  return [-(.227 + .013 * t) * across, .408 - .006 * t - (.044 + crown) * height, .023 + .217 * t];
}

// The front post and rail meet in a flared casting, visible below the
// upholstered arm. Both fillets return tangentially to the tubes.
function shoulder() {
  const s = new T.Shape();
  s.moveTo(.155, .499).lineTo(.163, .499);
  s.bezierCurveTo(.193, .502, .203, .493, .203, .462);
  s.lineTo(.22, .462).lineTo(.225, .575).lineTo(.207, .575);
  s.bezierCurveTo(.206, .54, .194, .519, .164, .516);
  s.lineTo(.155, .516).closePath();
  return smoothNormals(new T.ExtrudeGeometry(s, {
    depth: .012, bevelThickness: .004, bevelSize: .002, bevelSegments: 3, curveSegments: 7,
  }).rotateY(-Math.PI / 2));
}

// P62668X2 Maya. Continuous wraparound back with a reveal over the seat.
export function accent(k) {
  const chair = k.group();
  const cloth = k.mat("fabric", "#999793");
  const thread = k.mat("matte", "#66615c");
  const frame = k.mat("metal", "#ac9f8c");
  const glides = k.mat("matte", "#312e28");
  shaded(k, chair, cloth, cushion(shell, 64),
    p => 1 - .34 * (1 - T.MathUtils.smoothstep(p.y, .435, .555)));
  shaded(k, chair, cloth, cushion(seat, 40),
    p => 1 - .29 * T.MathUtils.smoothstep(-p.z, .055, .185) - .16 * (1 - T.MathUtils.smoothstep(p.y, .37, .413)));
  const casting = shoulder();
  const lip = [];

  for (const side of [-1, 1]) {
    const join = t => Array.from({ length: 32 }, (_, i) => {
      const a = i * Math.PI / 16;
      return shell(side * t, rounded(Math.cos(a)), rounded(Math.sin(a)));
    });
    k.pipe(chair, thread, join(.435), .0015, true);
    topstitch(k, chair, thread, join(.449), .00065, true);
    for (let i = 0; i < 40; i++) {
      const t = side * Math.cos(i * Math.PI / 40);
      lip.push(seat(t, side * (1 - t ** 16) ** .45, 0));
    }

    // Satin frame wraps below the arm, flowing into the front post.
    const x = .248 * side;
    const rail = Array.from({ length: 12 }, (_, i) => {
      const t = side * (.37 + i * .052);
      const [rx, ry, rz] = shell(t, -((1 - t ** 16) ** .45), 0);
      return [rx, ry - .005, rz];
    });
    k.pipe(chair, frame, rail, .0095);
    k.mesh(chair, frame, casting, [.251 * side + .006, 0, 0]);
    k.pipe(chair, frame, [[x, .32, .21], [x, .36, .21], [.225 * side, .373, .20],
      [.19 * side, .381, .155], [.18 * side, .384, -.125]], .01);

    for (const [footX, footZ, topX, topZ, y] of [
      [.247, .194, .249, .216, .578],
      [.225, -.23, .169, -.146, .445],
    ]) {
      const foot = new T.Vector3(side * footX, .004, footZ);
      const direction = new T.Vector3(side * topX, y, topZ).sub(foot);
      const mid = foot.clone().addScaledVector(direction, .5);
      const leg = k.cylinder(chair, frame, .012, .007, direction.length(), mid.toArray(), 20);
      leg.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), direction.normalize());
      const sleeve = k.cylinder(chair, frame, .0084, .008, .016,
        foot.clone().addScaledVector(direction, .009).toArray(), 16);
      sleeve.quaternion.copy(leg.quaternion);
      k.cylinder(chair, glides, .007, .006, .006, [foot.x, .003, foot.z], 16);
    }
  }
  k.pipe(chair, thread, lip, .00165, true);
  return finishChair(k, chair);
}
