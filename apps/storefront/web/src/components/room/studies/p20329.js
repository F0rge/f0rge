import * as T from "three";
import { finishChair as batch, glassTop } from "./dining.js";
import { kidman } from "./p20328.js";

// P20329 • Champagne Kidman loveseat, three channels and two round scatters.
export function main(k) {
  return kidman(k, 1.88, "#dfd1c1");
}

// P61350 • Gold Kinita. The rectangular steel bars meet flush at the forks.
// The coordinates below follow the centrelines in an elevation of each face.
function lattice(k, face, gold, halfSpan, end) {
  const bottom = 0.009;
  const top = 0.379;
  const corner = (x, y) => new T.Vector2(x, y);
  const horizontal = new T.Vector2(1, 0);
  const vertical = new T.Vector2(0, 1);

  // Cut both edges of a bar parallel to the member it joins. Each cut
  // extends into that member, with the smaller bar set back at the surface.
  function bar(a, b, startCut, endCut, depth = 0.015) {
    const axis = b.clone().sub(a).normalize();
    function cut(point, direction) {
      const offset = direction.clone().multiplyScalar(0.0075 / axis.cross(direction));
      return [point.clone().sub(offset), point.clone().add(offset)];
    }
    const [a0, a1] = cut(a, startCut);
    const [b0, b1] = cut(b, endCut);
    const shape = new T.Shape([a0, b0, b1, a1]);
    const tube = new T.ExtrudeGeometry(shape, {
      depth: depth - 0.0012,
      bevelSize: 0.0006,
      bevelThickness: 0.0006,
      bevelSegments: 2,
    });
    k.mesh(face, gold, tube, [0, 0, 0.0006 - depth / 2]);
    return { axis, at: (t) => a.clone().lerp(b, t) };
  }

  for (const y of [bottom, top]) {
    k.box(face, gold, [2 * halfSpan - 0.018, 0.018, 0.018], [0, y, 0], 0.0009);
  }
  if (end) {
    const diagonal = bar(corner(-0.239, bottom), corner(0.246, top), horizontal, horizontal);
    bar(diagonal.at(0.49), corner(halfSpan, 0.104), diagonal.axis, vertical, 0.0135);
    return;
  }

  const left = bar(corner(-halfSpan, 0.112), corner(-0.045, top), vertical, horizontal);
  const right = bar(corner(-0.146, bottom), corner(halfSpan, 0.287), horizontal, vertical);
  bar(left.at(0.49), right.at(0.264), left.axis, right.axis, 0.0135);
  bar(right.at(0.71), corner(0.519, bottom), right.axis, horizontal, 0.0135);
}

export function accent(k) {
  const g = k.group();
  const gold = k.mat("chrome", "#e7b554");
  const glass = k.mat("glass", "#e3f3f2");
  const pads = k.mat("matte", "#534937");
  const x = 0.589;
  const z = 0.289;

  const front = k.group(g);
  front.position.z = z;
  lattice(k, front, gold, x, false);
  const side = k.group(g);
  side.position.x = x;
  side.rotation.y = Math.PI / 2;
  lattice(k, side, gold, z, true);

  for (const face of [front, side]) {
    const opposite = face.clone();
    opposite.rotation.y += Math.PI;
    opposite.position.negate();
    g.add(opposite);
  }

  // The corner pads sit between the gold frame and the polished plate.
  // Leave the entire glass perimeter exposed, including the green cut edge.
  const edge = glassTop(k, g, glass, 1.2, 0.6, 0.4, 0.0105, 0.003);
  edge.color.set("#19524a");
  for (const sign of [-1, 1]) {
    for (const along of [-z, z]) {
      k.box(g, gold, [0.018, 0.388, 0.018], [sign * x, 0.194, along], 0.001);
      // Each bearing pad locates in a shallow polished socket.
      const seat = sign * (x - .023);
      k.cylinder(g, gold, .008, .0085, .001, [seat, .3885, along], 20);
      k.cylinder(g, pads, .006, .006, .0005, [seat, .38925, along], 20);
    }
  }
  return batch(k, g);
}
