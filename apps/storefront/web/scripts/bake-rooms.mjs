// Orthographic visibility bake. A Fibonacci sphere of directions samples
// the full hemisphere at every vertex, weighted by its projected area.
// Only the resulting visibility bytes ship to the browser.
import * as T from "three";
import { groundSize, surfaces } from "../src/components/room/studies/shading.js";
import { kit } from "../src/components/room/studies/kit.js";
import { materials } from "../src/components/room/studies/materials.js";

const resolution = 768;
const samples = 96;

// Rasterise both sides to include thin sheets. Coordinates are in texels
// except for depth, which is in metres towards the light.
function raster(depth, p, a, b, c) {
  const x = p[a], y = p[a + 1], z = p[a + 2];
  const bx = p[b] - x, by = p[b + 1] - y, bz = p[b + 2] - z;
  const cx = p[c] - x, cy = p[c + 1] - y, cz = p[c + 2] - z;
  const area = bx * cy - by * cx;
  if (Math.abs(area) < 1e-7) return;
  const x0 = Math.ceil(x + Math.min(0, bx, cx)), x1 = x + Math.max(0, bx, cx);
  const y0 = Math.ceil(y + Math.min(0, by, cy)), y1 = y + Math.max(0, by, cy);
  for (let row = y0; row <= y1; row++) {
    for (let col = x0; col <= x1; col++) {
      const u = ((col - x) * cy - (row - y) * cx) / area;
      const v = ((row - y) * bx - (col - x) * by) / area;
      if (u < 0 || v < 0 || u + v > 1) continue;
      const i = row * resolution + col;
      depth[i] = Math.max(depth[i], z + u * bz + v * cz);
    }
  }
}

function bake(group) {
  const { meshes, count, signature } = surfaces(group);
  const box = new T.Box3().setFromObject(group, true);
  const { center, radius } = box.getBoundingSphere(new T.Sphere());
  const span = box.getSize(new T.Vector3()).multiplyScalar(1.5);
  const ground = new Float32Array(groundSize ** 2);
  let sky = 0;
  const scale = (resolution - 4) / (radius * 2);
  const positions = [], normals = [], indices = [];
  const v = new T.Vector3();
  for (const { geometry, matrixWorld } of meshes) {
    const start = positions.length;
    const { position, normal } = geometry.attributes;
    const transform = new T.Matrix3().getNormalMatrix(matrixWorld);
    for (let i = 0; i < position.count; i++) {
      v.fromBufferAttribute(position, i).applyMatrix4(matrixWorld).sub(center).toArray(positions, start + 3*i);
      v.fromBufferAttribute(normal, i).applyNormalMatrix(transform).toArray(normals, start + 3*i);
    }
    const index = geometry.index;
    for (let i = 0; i < (index?.count ?? position.count); i++) indices.push(start + 3 * (index ? index.getX(i) : i));
  }
  const depth = new Float32Array(resolution ** 2), projected = new Float32Array(positions.length);
  const total = new Float32Array(count), open = new Float32Array(count);
  const light = new T.Vector3(), right = new T.Vector3(), up = new T.Vector3();
  for (let s = 0; s < samples; s++) {
    light.setFromSphericalCoords(1, Math.acos(1 - (2*s + 1) / samples), s * Math.PI * (3 - Math.sqrt(5)));
    right.set(light.z, 0, -light.x).normalize();
    up.crossVectors(light, right);
    for (let i = 0; i < positions.length; i += 3) {
      v.fromArray(positions, i);
      projected[i] = resolution/2 + scale * v.dot(right);
      projected[i + 1] = resolution/2 + scale * v.dot(up);
      projected[i + 2] = v.dot(light);
    }
    depth.fill(-Infinity);
    for (let i = 0; i < indices.length; i += 3) raster(depth, projected, indices[i], indices[i + 1], indices[i + 2]);
    // Reuse the upper hemisphere for the rug. The mask extends a quarter
    // of the width past each side, matching the local plane under the piece.
    if (light.y > 0) {
      sky += light.y;
      for (let i = 0; i < ground.length; i++) {
        const x = ((i % groundSize + .5) / groundSize - .5) * span.x;
        const z = ((Math.floor(i / groundSize) + .5) / groundSize - .5) * span.z;
        v.set(x, -span.y / 3, z);
        const col = Math.round(resolution/2 + scale * v.dot(right));
        const row = Math.round(resolution/2 + scale * v.dot(up));
        if (row < 0 || col < 0 || row >= resolution || col >= resolution) continue;
        if (depth[row * resolution + col] > v.dot(light)) ground[i] += light.y;
      }
    }
    for (let vertex = 0; vertex < count; vertex++) {
      const i = vertex * 3;
      const cosine = v.fromArray(normals, i).dot(light);
      if (cosine <= 0) continue;
      total[vertex] += cosine;
      const pixel = Math.round(projected[i + 1]) * resolution + Math.round(projected[i]);
      // Offset along the surface normal by roughly one texel to prevent
      // grazing light from letting a triangle shadow its own vertices.
      if ((depth[pixel] - projected[i + 2]) * cosine < .0015 + .8 / scale) open[vertex] += cosine;
    }
  }
  const bytes = Buffer.alloc(4 + ground.length + count);
  bytes.writeUInt32BE(signature);
  for (let i = 0; i < ground.length; i++) {
    const x = i % groundSize, y = Math.floor(i / groundSize);
    const edge = Math.min(x, y, groundSize - 1 - x, groundSize - 1 - y);
    bytes[i + 4] = Math.round(255 * ground[i] / sky * T.MathUtils.smoothstep(edge, 0, 13));
  }
  for (let i = 0; i < count; i++) bytes[i + 4 + ground.length] = total[i] ? Math.round(255 * open[i] / total[i]) : 255;
  return bytes;
}

export async function bakeRoom({ sku, companion }) {
  const model = await import("../src/components/room/studies/" + sku.toLowerCase() + ".js");
  const k = kit(materials());
  const main = bake(model.main(k));
  return companion ? Buffer.concat([main, bake(model.accent(k))]) : main;
}
