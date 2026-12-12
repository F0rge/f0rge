import * as T from "three";

// Blend visibility with local colour rather than darkening the whole room.
// Glass and threads stay out of the bake. The depth pass fills in fine edges.
export function contacts(items, m, atlas) {
  for (const [id, g] of Object.entries(items))
    for (const mesh of g.children) {
      const key = ["sofa", "chair", "walnut"].find((k) => mesh.material === m[k]);
      if (!key) continue;
      const shade = atlas[id + "-" + key];
      const geo = mesh.geometry;
      if (shade.length !== geo.attributes.position.count) throw Error("Stale shadow map");
      if (!geo.attributes.color) {
        geo.setAttribute("color", new T.BufferAttribute(new Float32Array(shade.length * 3).fill(1), 3));
        mesh.material = mesh.material.clone();
        mesh.material.vertexColors = true;
      }
      const color = geo.attributes.color;
      for (let i = 0; i < shade.length; i++) {
        const v = shade[i] / 255;
        const light = Math.pow(0.11 + 0.89 * v, 1.12);
        color.setXYZ(
          i,
          color.getX(i) * (0.045 + 0.955 * light),
          color.getY(i) * light,
          color.getZ(i) * light,
        );
      }
    }
  const { width: w, height: h } = atlas;
  const rug = atlas.rug;
  const field = new Uint8Array(w * h);
  for (let y = 1; y < h - 1; y++)
    for (let x = 1; x < w - 1; x++) {
      const k = y * w + x;
      const avg = (4 * rug[k] + rug[k - 1] + rug[k + 1] + rug[k - w] + rug[k + w]) / 8;
      field[k] = 255 * Math.pow(avg / 255, 1.48);
    }
  const shade = new T.DataTexture(field, w, h, T.RedFormat);
  shade.magFilter = T.LinearFilter;
  shade.minFilter = T.LinearMipmapLinearFilter;
  shade.generateMipmaps = true;
  shade.needsUpdate = true;
  m.rug.aoMap = shade;
  m.rug.aoMapIntensity = 0.9;
  // Rectangular window light also contributes to direct diffuse.
  m.rug.onBeforeCompile = (shader) => {
    shader.fragmentShader = shader.fragmentShader.replace(
      "#include <aomap_fragment>",
      "#include <aomap_fragment>\n reflectedLight.directDiffuse *= mix(0.26,1.,ambientOcclusion);",
    );
  };
}
