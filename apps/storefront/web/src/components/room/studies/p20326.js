import * as T from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { kidman } from "./p20328.js";

// P20326 • Kidman Sofa, Pebble Grey. Four channels and four ivory scatters.
export function main(k) {
  return kidman(k, 2.32, "#929094");
}

// Keep the grey veins continuous over the eased edge and down the cut faces.
// Oblique projection gives the narrow vertical faces the same grain scale.
function marbleTop() {
  const stone = new RoundedBoxGeometry(1.36, 0.032, 0.86, 5, 0.005);
  const { position, uv } = stone.attributes;
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i);
    const y = position.getY(i);
    const z = position.getZ(i);
    uv.setXY(i, 0.5 + 0.9 * z + 0.45 * y, 0.5 - 0.85 * x + 0.78 * y);
  }
  return stone;
}

// Each transverse runner turns up at both ends and sits flush with the stone.
// Sweep the whole section at once to avoid a joint across the polished bend.
function runner() {
  const shape = new T.Shape();
  shape.moveTo(-0.448, 0.008);
  shape.lineTo(-0.448, 0.396);
  shape.lineTo(-0.432, 0.396);
  shape.lineTo(-0.432, 0.027);
  shape.quadraticCurveTo(-0.432, 0.023, -0.428, 0.023);
  shape.lineTo(0.428, 0.023);
  shape.quadraticCurveTo(0.432, 0.023, 0.432, 0.027);
  shape.lineTo(0.432, 0.396);
  shape.lineTo(0.448, 0.396);
  shape.lineTo(0.448, 0.008);
  shape.lineTo(-0.448, 0.008);
  return new T.ExtrudeGeometry(shape, {
    depth: 0.074, curveSegments: 5, bevelSegments: 4,
    bevelSize: 0.002, bevelThickness: 0.002,
  }).translate(0, 0, -0.037).rotateY(Math.PI / 2);
}

// P62675PC2 • Serena Chrome Coffee Table, 140 × 90 × 40 cm overall.
// Rail sections and the concealed support beneath the marble are estimated.
export function accent(k) {
  const g = k.group();
  const chrome = k.mat("chrome", "#f7f6f3");
  const marble = k.mat("marble", "#fffefb");
  const gasket = k.mat("matte", "#534f4a");
  const glide = k.mat("matte", "#282422");

  k.mesh(g, marble, marbleTop(), [0, 0.384, 0]);
  k.box(g, gasket, [1.35, 0.004, 0.85], [0, 0.366, 0], 0.001);

  const transverse = runner();
  for (const sign of [-1, 1]) {
    // Slim apron around the underside, open through the centre.
    k.box(g, chrome, [1.36, 0.032, 0.036], [0, 0.348, sign * 0.412], 0.002);
    k.box(g, chrome, [0.036, 0.032, 0.788], [sign * 0.662, 0.348, 0], 0.002);

    const x = sign * 0.41;
    k.mesh(g, chrome, transverse, [x, 0, 0]);
    for (const end of [-1, 1]) {
      k.box(g, glide, [0.071, 0.006, 0.06], [x, 0.003, end * 0.416], 0.002);
    }

    // The central spine meets each runner in the same plane at floor level.
    k.box(g, chrome, [0.231, 0.019, 0.078], [sign * 0.5645, 0.0155, 0], 0.002);
    k.box(g, chrome, [0.02, 0.392, 0.078], [sign * 0.69, 0.202, 0], 0.002);
    k.box(g, glide, [0.056, 0.006, 0.071], [sign * 0.667, 0.003, 0], 0.002);
  }
  k.box(g, chrome, [0.742, 0.019, 0.078], [0, 0.0155, 0], 0.002);
  return g;
}
