import { visibility } from "./images.js";
import { contacts } from "./indirect.js";
import { liveEnvironment, sceneResources } from "./resources.js";
import { interior, placement } from "./interior.js";
import { contactPass, lighting } from "./lighting.js";
import { finishes } from "./materials.js";
import { furniture } from "./models.js";
import { reflectGlass } from "./reflection.js";

// The caller owns the renderer and controls. Each room owns its graphics
// resources, including render targets outside the scene graph.
export async function prepareScene(renderer, scene, camera, signal) {
  const { own, release } = sceneResources(renderer, scene);
  const loading = new AbortController();
  const cancel = () => loading.abort();
  const dispose = () => {
    cancel();
    release();
  };

  signal?.throwIfAborted();
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    // Load the procedural textures alongside the contact maps once WebGL is ready.
    const [atlas, { drawMaps, fullQuality }] = await Promise.all([
      visibility(loading.signal),
      import("./fine.js"),
    ]);
    loading.signal.throwIfAborted();
    const m = finishes(drawMaps());
    const items = furniture(m);
    const cutaway = interior(scene, m, items);
    contacts(items, m, atlas);
    const [x, , z] = placement.kinita;
    const environment = liveEnvironment(renderer, scene, items.kinita, [x, 0.31, z], own);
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
