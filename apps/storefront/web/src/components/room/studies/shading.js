import * as T from "three";

// A piece is baked in isolation, before placement. A single chair field can
// then serve every seat, and a missing companion never leaves phantom shade.
export const groundSize = 96;

export function surfaces(group) {
  group.updateMatrixWorld(true);
  const meshes = [];
  let count = 0, signature = 2166136261;
  function mix(n) {
    signature = Math.imul(signature ^ n, 16777619);
  }
  mix(groundSize);
  group.traverse(mesh => {
    if (!mesh.isMesh || mesh.material.transparent) return;
    const { position } = mesh.geometry.attributes;
    meshes.push(mesh);
    count += position.count;
    mix(position.count);
    mix(mesh.geometry.index?.count ?? 0);
    // Compare the layout at millimetre precision across Node and WebGL.
    for (const n of mesh.matrixWorld.elements) mix(Math.round(n * 1000));
    for (let i = 0; i < position.count; i += 83) {
      mix(Math.round(position.getX(i) * 1000));
      mix(Math.round(position.getY(i) * 1000));
      mix(Math.round(position.getZ(i) * 1000));
    }
  });
  return { meshes, count, signature: signature >>> 0 };
}

// Every block contains a layout signature, a square ground field and one
// visibility byte per vertex. Stale or missing bakes leave live shadows intact.
export function applyVisibility(group, bytes) {
  const { meshes, count, signature } = surfaces(group);
  const header = 4 + groundSize ** 2;
  if (bytes.length < count + header || new DataView(bytes.buffer, bytes.byteOffset).getUint32(0) !== signature) return;
  const paints = new Map();
  let offset = header;
  for (const mesh of meshes) {
    const { material, geometry } = mesh;
    const { position, color } = geometry.attributes;
    const cloth = ["fabric", "velvet", "linen", "leather"].includes(material.name);
    // Broad, sparsely triangulated panels need a gentler gradient than
    // high-density upholstery. Preserve the tailor's existing vertex tints.
    const strength = cloth ? .86 : material.metalness > .5 ? .5 : .36;
    const tint = new T.BufferAttribute(new Float32Array(position.count * 3), 3);
    for (let i = 0; i < position.count; i++) {
      const light = 1 - strength * (1 - bytes[offset++] / 255);
      tint.setXYZ(i, (color?.getX(i) ?? 1) * (.04 + .96 * light),
        (color?.getY(i) ?? 1) * light, (color?.getZ(i) ?? 1) * light);
    }
    // Kit primitives can share a shape while occupying different places.
    const shaded = new T.BufferGeometry();
    shaded.index = geometry.index;
    shaded.attributes = { ...geometry.attributes, color: tint };
    mesh.geometry = shaded;
    if (!material.vertexColors) {
      if (!paints.has(material)) {
        const paint = material.clone();
        paint.vertexColors = true;
        paints.set(material, paint);
      }
      mesh.material = paints.get(material);
    }
  }
  return { ground: bytes.subarray(4, header), remaining: bytes.subarray(offset) };
}
