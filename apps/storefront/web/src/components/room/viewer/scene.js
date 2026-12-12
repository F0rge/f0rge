import { visibility } from "./images.js";
import { contacts } from "./indirect.js";
import { interior } from "./interior.js";
import { contactPass, lighting } from "./lighting.js";
import { finishes } from "./materials.js";
import { furniture } from "./models.js";
import { reflectGlass } from "./reflection.js";

// Start the selected mode and the shared contact map downloads in parallel.
// Fine detail generates its own surfaces and never requests the smooth maps.
async function loadMode(fine, signal) {
  if (fine) return { mode: await import("./fine.js") };
  const mode = await import("./smooth.js");
  return { mode, baked: await mode.bakedSurfaces(signal) };
}

// The caller owns the renderer and controls. Each room owns its graphics
// resources, including targets outside the scene graph and inactive geometry.
export async function prepareScene(renderer, scene, camera, fine, signal) {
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
      own(node.userData.orbit);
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
    const [atlas, { mode, baked }] = await Promise.all([
      visibility(loading.signal),
      loadMode(fine, loading.signal),
    ]);
    loading.signal.throwIfAborted();
    const m = finishes(fine ? mode.drawMaps() : baked.maps);
    const items = furniture(m, fine);
    const cut = interior(scene, m, items, fine);
    contacts(items, m, atlas);
    const sconces = [];
    let environment, quality;
    if (fine) {
      environment = mode.liveEnvironment(renderer, scene, items, own);
      quality = mode.fullQuality(renderer);
    } else {
      scene.environment = own(baked.studio);
      own(baked.day);
      own(baked.night);
      environment = (evening) => (evening ? baked.night : baked.day);
      quality = mode.motionQuality(renderer, items, m);
      // A constant light count avoids shader recompilation during a drag.
      scene.traverse((node) => {
        if (node.userData.sconce) sconces.push([node, node.parent]);
        if (node.userData.orbit) own(node.geometry);
      });
      for (const [lamp] of sconces) scene.attach(lamp);
    }
    const lights = lighting(renderer, scene, m);
    const reflect = reflectGlass(renderer, scene, m, environment, fine);
    const contact = contactPass(renderer, scene, own);
    const shade = (view = camera) => contact(view);
    return { items, cut, lights, reflect, shade, quality, sconces, dispose };
  } catch (error) {
    dispose();
    throw error;
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}
