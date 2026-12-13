import * as T from "three";
import { mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";

// Profile in plan with a polished eased edge, standing on the XZ plane.
function solid(shape, height, bevel) {
  const geo = new T.ExtrudeGeometry(shape, {
    depth: height - 2 * bevel, bevelThickness: bevel, bevelSize: bevel,
    bevelSegments: 4, curveSegments: 16,
  });
  geo.rotateX(-Math.PI / 2).translate(0, bevel, 0);
  geo.deleteAttribute("normal");
  const surface = mergeVertices(geo);
  surface.computeVertexNormals();
  return surface;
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
  const { uv } = top.attributes;
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, uv.getX(i) * .307 + .5, uv.getY(i) * .48 + .5);
  }
  k.mesh(table, stone, top, [0, .743, 0]);
  k.box(table, k.mat("metal", "#554733"), [2.26, .012, .63], [0, .738, 0], .005);

  // The gold blades have a fuller curved outside and a shallow inside face.
  const profile = new T.Shape();
  profile.moveTo(-.006, -.238);
  profile.bezierCurveTo(.109, -.154, .109, .154, -.006, .238);
  profile.quadraticCurveTo(-.023, .25, -.026, .228);
  profile.bezierCurveTo(-.062, .067, -.062, -.067, -.026, -.228);
  profile.quadraticCurveTo(-.023, -.25, -.006, -.238);
  const blade = solid(profile, .734, .004);
  for (const [x, yaw] of [[-1.026, Math.PI + .36], [0, .21], [1.026, -.36]]) {
    k.mesh(table, gold, blade, [x, 0, 0]).rotation.y = yaw;
  }
  return table;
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
    uv.setXY(i, uv.getX(i), (t + 1) * rings / 64);
  }
  geo.computeVertexNormals();
  return geo;
}

function shell(t, vertical, inward) {
  const angle = 1.86 * t;
  const x = (.26091 + .005 * vertical - .039 * inward) * Math.sin(angle);
  const y = .575 + (.145 - .074 * t * t) * vertical;
  const z = .029 - (.2283 + .009 * vertical - .038 * inward) * Math.cos(angle) + .125 * t ** 4;
  return [x, y, z];
}

// P62668X2 Maya. Continuous wraparound back with a reveal over the seat.
export function accent(k) {
  const chair = k.group();
  const cloth = k.mat("fabric", "#999793");
  const thread = k.mat("matte", "#66615c");
  const frame = k.mat("metal", "#ac9f8c");
  const glides = k.mat("matte", "#312e28");
  k.mesh(chair, cloth, cushion(shell, 64));
  k.mesh(chair, cloth, cushion((t, across, height) => [
    -(.227 + .013 * t) * across, .408 - .006 * t - .044 * height, .023 + .217 * t,
  ], 32));

  for (const side of [-1, 1]) {
    const join = Array.from({ length: 32 }, (_, i) => {
      const a = i * Math.PI / 16;
      return shell(side * .435, rounded(Math.cos(a)), rounded(Math.sin(a)));
    });
    k.pipe(chair, thread, join, .00095, true);

    // Satin frame wraps below the arm, flowing into the front post.
    const x = .248 * side;
    const rail = Array.from({ length: 12 }, (_, i) => {
      const t = side * (.28 + i * .06);
      const [rx, ry, rz] = shell(t, -((1 - t ** 16) ** .45), 0);
      return [rx, ry - .005, rz];
    });
    k.pipe(chair, frame, [...rail, [x, .544, .211], [x, .579, .216]], .0095);
    k.pipe(chair, frame, [[x, .32, .21], [x, .36, .21], [.225 * side, .373, .20],
      [.19 * side, .381, .155], [.18 * side, .384, -.125]], .01);

    for (const [footX, footZ, topX, topZ, y] of [
      [.247, .194, .249, .216, .578],
      [.225, -.23, .169, -.151, .449],
    ]) {
      const foot = new T.Vector3(side * footX, .004, footZ);
      const direction = new T.Vector3(side * topX, y, topZ).sub(foot);
      const mid = foot.clone().addScaledVector(direction, .5);
      const leg = k.cylinder(chair, frame, .012, .007, direction.length(), mid.toArray(), 20);
      leg.quaternion.setFromUnitVectors(new T.Vector3(0, 1, 0), direction.normalize());
      k.cylinder(chair, glides, .007, .006, .006, [foot.x, .003, foot.z], 16);
    }
  }
  return chair;
}
