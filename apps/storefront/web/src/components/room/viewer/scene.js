import { visibility } from "./images.js";
import { contacts } from "./indirect.js";
import { interior } from "./interior.js";
import { contactPass, lighting } from "./lighting.js";
import { finishes } from "./materials.js";
import { furniture } from "./models.js";
import { reflectGlass } from "./reflection.js";

// The caller owns the renderer and controls. Each room owns its graphics
// resources, including render targets outside the scene graph.
export async function prepareScene(renderer, scene, camera, signal) {
  const resources = new Set();
  function own(resource) {
    if (resource?.dispose) resources.add(resource);
    return resource;
  }

  const loading = new AbortController();
  const cancel = () => loading.abort();
  const dispose = () => {
    cancel();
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

  signal?.throwIfAborted();
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    // Load the procedural textures alongside the contact maps once WebGL is ready.
    const [atlas, { drawMaps, liveEnvironment, fullQuality }] = await Promise.all([
      visibility(loading.signal),
      import("./fine.js"),
    ]);
    loading.signal.throwIfAborted();
    const m = finishes(drawMaps());
    const items = furniture(m);
    const cutaway = interior(scene, m, items);
    contacts(items, m, atlas);
    const environment = liveEnvironment(renderer, scene, items, own);
    const quality = fullQuality(renderer);
    const { lights, updateSconces } = lighting(renderer, scene, m);
    const cut = (view, plan) => {
      cutaway(view, plan);
      updateSconces();
    };
    const reflect = reflectGlass(renderer, scene, m, environment);
    const contact = contactPass(renderer, scene, own);
    const shade = (view = camera) => contact(view);
    return { items, cut, lights, reflect, shade, quality, dispose };
  } catch (error) {
    dispose();
    throw error;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}
