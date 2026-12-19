import * as T from "three";
import { mergeGeometries, mergeVertices } from "three/addons/utils/BufferGeometryUtils.js";

// The face and the green cut edge share the same outline. A bevel at each
// lip catches the room reflection even when the top is seen almost edge-on.
export function glassTop(k, table, glass, width, depth, height, thickness, radius) {
  const bevel = Math.min(.0026, thickness * .17);
  const shape = new T.Shape();
  if (radius === width / 2 && width === depth) {
    shape.absarc(0, 0, radius - bevel, 0, Math.PI * 2);
  } else {
    for (let i = 0; i < 4; i++) {
      const x = (width / 2 - radius) * (i === 0 || i === 3 ? 1 : -1);
      const z = (depth / 2 - radius) * (i < 2 ? 1 : -1);
      shape.absarc(x, z, radius - bevel, i * Math.PI / 2, (i + 1) * Math.PI / 2);
    }
    shape.closePath();
  }
  const slab = new T.ExtrudeGeometry(shape, {
    depth: thickness - bevel * 2, bevelSize: bevel, bevelThickness: bevel,
    bevelSegments: 3, curveSegments: width === depth ? 96 : 8,
  }).rotateX(-Math.PI / 2).translate(0, height - thickness + bevel, 0);
  const [faces, sides] = slab.groups;
  slab.setDrawRange(faces.start, faces.count);
  const facesPaint = glass.clone();
  facesPaint.opacity = .22;
  k.mesh(table, facesPaint, slab);
  const strip = new T.BufferGeometry();
  strip.setAttribute("position", new T.BufferAttribute(slab.attributes.position.array.slice(sides.start * 3), 3));
  const edge = mergeVertices(strip, .000001);
  edge.computeVertexNormals();
  // The long optical path through the edge reads almost opaque. The inner
  // surface on the far side is visible through the top, even from above.
  // Shorter paths at the two polished lips transmit more light. Grade the
  // cut itself, leaving the broad faces clear and the lower arris darker.
  const polish = k.mat("chrome", "#669689").clone();
  polish.side = T.DoubleSide;
  polish.metalness = .52;
  polish.roughness = .085;
  polish.vertexColors = true;
  const { position } = edge.attributes;
  const tones = [];
  for (let i = 0; i < position.count; i++) {
    const y = height - position.getY(i);
    const lip = 1 - T.MathUtils.smoothstep(Math.min(y, thickness - y), 0, bevel);
    const light = .81 - .39 * y / thickness + lip * 1.65;
    tones.push(light, light, light);
  }
  edge.setAttribute("color", new T.Float32BufferAttribute(tones, 3));
  k.mesh(table, polish, edge);
  return polish;
}

// The same dye can cover several panels. Keep one vertex-colour variant
// per kit material so those panels can still share a draw call.
const shadedMaterials = new WeakMap();

export function shaded(k, group, paint, geo, shade, at) {
  if (!shadedMaterials.has(paint)) {
    const material = paint.clone();
    material.vertexColors = true;
    shadedMaterials.set(paint, material);
  }
  const { position } = geo.attributes;
  const colors = new T.BufferAttribute(new Float32Array(position.count * 3), 3);
  const p = new T.Vector3();
  for (let i = 0; i < position.count; i++) {
    const value = shade(p.fromBufferAttribute(position, i), i);
    colors.setXYZ(i, value, value, value);
  }
  geo.setAttribute("color", colors);
  return k.mesh(group, shadedMaterials.get(paint), geo, at);
}

// Size the tessellation to the actual length of each seam. A needle line
// leaves a small break between the raised segments of thread.
export function topstitch(k, group, paint, points, radius, closed = false) {
  const path = new T.CatmullRomCurve3(points.map(p => new T.Vector3(...p)), closed);
  const length = path.getLength();
  const count = 2 * Math.ceil(length / .0055);
  const geo = new T.TubeGeometry(path, count, radius, 3, closed);
  geo.setIndex(Array.from(geo.index.array).filter((_, i) => i % 36 < 18));
  const uv = geo.attributes.uv;
  for (let i = 0; i < uv.count; i++) {
    uv.setXY(i, uv.getX(i) * length, uv.getY(i) * radius * 2 * Math.PI);
  }
  return k.mesh(group, paint, geo);
}

// Batch the static chair before the arrangement clones it. The kit shares
// geometries between legs, so bake each local transform into a copy.
export function finishChair(k, chair) {
  chair.updateMatrixWorld(true);
  const groups = new Map();
  chair.traverse(part => {
    if (!part.isMesh) return;
    if (!groups.has(part.material)) groups.set(part.material, []);
    groups.get(part.material).push(part);
  });
  chair.clear();
  for (const [paint, parts] of groups) {
    if (parts.length === 1) {
      const part = parts[0];
      part.clear();
      part.matrixWorld.decompose(part.position, part.quaternion, part.scale);
      chair.add(part);
      continue;
    }
    const geometries = parts.map(part => {
      const geo = part.geometry.clone().applyMatrix4(part.matrixWorld);
      if (!geo.index) geo.setIndex(Array.from({ length: geo.attributes.position.count }, (_, i) => i));
      return geo;
    });
    k.mesh(chair, paint, mergeGeometries(geometries));
  }
  return chair;
}
