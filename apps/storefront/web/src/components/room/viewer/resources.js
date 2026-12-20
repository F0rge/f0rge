import * as T from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";

// Track both the scene graph and off-screen passes for one visit.
export function sceneResources(renderer, scene) {
  const resources = new Set();
  function own(resource) {
    if (resource?.dispose) resources.add(resource);
    return resource;
  }

  const release = () => {
    scene.traverse((node) => {
      own(node.shadow);
      own(node.geometry);
      if (node.isInstancedMesh || node.isReflector) own(node);
      if (!node.material || node.isReflector) return;
      own(node.material);
      // Three keeps the lighting lookups outside the material maps. Their
      // dispose listeners otherwise retain the renderer across room visits.
      const uniforms = renderer.properties.get(node.material).uniforms;
      own(uniforms?.dfgLUT?.value);
      own(uniforms?.ltc_1?.value);
      own(uniforms?.ltc_2?.value);
      for (const value of Object.values(node.material)) {
        if (value?.isTexture && !value.isRenderTargetTexture) own(value);
      }
    });
    for (const resource of resources) resource.dispose();
    resources.clear();
    scene.environment = null;
    scene.clear();
  };

  return { own, release };
}

// Render the actual room into a floating-point cube once for each
// lighting mode. Hide the table while capturing its own environment.
export function liveEnvironment(renderer, scene, piece, position, own) {
  const pmrem = own(new T.PMREMGenerator(renderer));
  const studio = new RoomEnvironment();
  try {
    scene.environment = own(pmrem.fromScene(studio, 0.025)).texture;
  } finally {
    studio.dispose();
  }
  if (!renderer.extensions.has("EXT_color_buffer_float")) return () => scene.environment;
  const maps = new Map();
  const capture = own(new T.WebGLCubeRenderTarget(192, { type: T.HalfFloatType }));
  const probe = new T.CubeCamera(0.11, 18, capture);
  probe.position.set(...position);
  return (evening) => {
    if (!maps.has(evening)) {
      piece.visible = false;
      try {
        probe.update(renderer, scene);
        maps.set(evening, own(pmrem.fromCubemap(capture.texture)).texture);
      } finally {
        piece.visible = true;
      }
    }
    return maps.get(evening);
  };
}
