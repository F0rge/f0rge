import * as T from "three";
import { smoothNormals } from "./kit.js";
import { corner } from "./p20307pc3.js";

// P20302PC3, Solo 451 taupe upholstery on the shared Kidman frame.
export function main(k) {
  return corner(k, "#cfc2b6");
}

// Lotus P60857. Six unequal lobes, including a much broader one at the
// rear right. The outline and pedestal taper are estimated from the photos.
function scallopedTop() {
  const rim = new T.Shape();
  rim.moveTo(-0.598, 0.214);
  rim.bezierCurveTo(-0.598, 0.302, -0.5, 0.368, -0.398, 0.364);
  rim.bezierCurveTo(-0.17, 0.351, -0.26, 0.498, -0.085, 0.498);
  rim.bezierCurveTo(0.029, 0.498, 0.01, 0.341, 0.242, 0.378);
  rim.bezierCurveTo(0.481, 0.416, 0.598, 0.308, 0.598, 0.174);
  rim.bezierCurveTo(0.598, 0.032, 0.44, 0.003, 0.493, -0.101);
  rim.bezierCurveTo(0.547, -0.206, 0.494, -0.286, 0.372, -0.287);
  rim.bezierCurveTo(0.063, -0.291, 0.134, -0.498, -0.062, -0.498);
  rim.bezierCurveTo(-0.212, -0.498, -0.147, -0.235, -0.404, -0.288);
  rim.bezierCurveTo(-0.544, -0.317, -0.61, -0.226, -0.509, -0.103);
  rim.bezierCurveTo(-0.342, 0.101, -0.598, 0.064, -0.598, 0.214);
  const slab = new T.ExtrudeGeometry(rim, {
    depth: 0.012, bevelSize: 0.002, bevelThickness: 0.004,
    bevelSegments: 4, curveSegments: 20,
  }).rotateX(-Math.PI / 2);

  // Carry the diagonal veneer across the top and around its eased edge.
  const { position, uv } = slab.attributes;
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i), y = position.getY(i), z = position.getZ(i);
    // Bias the lower bevel inwards while preserving the upper silhouette.
    const drop = Math.max(0, -y);
    position.setXYZ(i, x * (1 - 4 * drop), y, z * (1 - 4 * drop));
    uv.setXY(i, x + .21 * z, z - .21 * x + y);
  }
  return smoothNormals(slab);
}

// Pale, open pores in the charcoal finish. Both warp terms are periodic
// so the fine lines wrap continuously around the pedestal.
function grainMap() {
  const width = 256, height = 1024;
  const data = new Uint8Array(width * height * 4);
  const tau = 2 * Math.PI;
  let seed = 60857;
  for (let y = 0, i = 0; y < height; y++) {
    const v = tau * y / height;
    for (let x = 0; x < width; x++) {
      const u = tau * x / width;
      const bow = Math.sin(u + 2 * v) + 0.27 * Math.sin(2 * u - 5 * v)
        + 0.09 * Math.cos(5 * u - 17 * v);
      const rings = Math.sqrt(0.07 + 2 - 2 * Math.cos(v + 0.065 * bow));
      seed = (1664525 * seed + 1013904223) >>> 0;
      const noise = seed / 4294967296;
      const phase = 117 * rings + 0.74 * Math.sin(31 * v + u) + 1.36 * noise;
      const growth = 0.5 + 0.5 * Math.cos(7 * v + 0.41 * bow + Math.sin(3 * v));
      const pore = (0.5 + 0.5 * Math.cos(phase)) ** 6;
      const shade = 33 + 18 * noise + 8 * growth + (31 + 62 * noise) * pore * (0.32 + 0.68 * growth);
      data[i++] = shade;
      data[i++] = shade;
      data[i++] = shade;
      data[i++] = 255;
    }
  }
  const map = new T.DataTexture(data, width, height);
  map.wrapS = map.wrapT = T.RepeatWrapping;
  map.generateMipmaps = true;
  map.magFilter = T.LinearFilter;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.anisotropy = 4;
  map.needsUpdate = true;
  return map;
}

export function accent(k) {
  const table = k.group();
  const veneer = k.mat("wood", "#778693").clone();
  // The charcoal open-pore finish has its own grain and relief.
  veneer.normalMap = null;
  veneer.map = veneer.bumpMap = grainMap();
  veneer.map.repeat.set(.76, 2.45);
  veneer.bumpScale = 0.00055;
  k.mesh(table, veneer, scallopedTop(), [0, 0.374, 0]);

  const base = veneer.clone();
  base.map = base.bumpMap = veneer.map.clone();
  const girth = .44 * Math.PI;
  base.map.repeat.set(1.3, 4 / girth);
  base.color.set("#52616d");
  const section = [
    [0, 0.012], [0.26, 0.012], [0.265, 0.0125], [0.267, 0.014],
    [0.267, 0.017], [0.17, 0.36], [0.169, 0.363], [0.167, 0.365],
    [0.16, 0.366], [0.16, 0.37], [0.158, 0.371], [0, 0.371],
  ];
  const pedestal = new T.LatheGeometry(section.map(([r, h]) => new T.Vector2(r, h)), 112);
  const { position, uv } = pedestal.attributes;
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, position.getY(i), uv.getX(i) * girth);
  }
  k.mesh(table, base, pedestal, [0, 0, 0]);
  // Only the rolled brass lip is visible above the recessed underside.
  const lip = [[0, 0], [0.251, 0], [0.253, 0.001], [0.253, 0.002],
    [0.266, 0.002], [0.268, 0.0035], [0.269, 0.005], [0.269, 0.009],
    [0.268, 0.011], [0.266, 0.0125], [0, 0.0125]];
  const ring = new T.LatheGeometry(lip.map(([r, h]) => new T.Vector2(r, h)), 112);
  const band = ring.attributes;
  for (let i = 0; i < band.uv.count; i++) {
    band.uv.setXY(i, band.uv.getX(i) * .538 * Math.PI, band.position.getY(i));
  }
  k.mesh(table, k.mat("brass", "#d4aa60"), ring);
  return table;
}
