import * as T from "three";
import { contactPass } from "../viewer/lighting.js";
import { liveEnvironment, sceneResources } from "../viewer/resources.js";
import { direction, viewpoints } from "./camera.js";
import { gestures } from "./controls.js";
import { arrange } from "./arrangement.js";
import { contact, interior } from "./interior.js";
import { kit } from "./kit.js";
import { materials } from "./materials.js";

const models = {
  P20301PC3: () => import("./p20301pc3.js"),
  P35043PC2: () => import("./p35043pc2.js"),
  P36410PC2: () => import("./p36410pc2.js"),
  P60867PC2: () => import("./p60867pc2.js"),
  P61399: () => import("./p61399.js"),
  P61601: () => import("./p61601.js"),
  P61602: () => import("./p61602.js"),
  P62721PC2: () => import("./p62721pc2.js"),
  P62698PC2: () => import("./p62698pc2.js"),
  P62699PC3: () => import("./p62699pc3.js"),
  P62687PC4: () => import("./p62687pc4.js"),
  P62686PC4: () => import("./p62686pc4.js"),
  P20307PC3: () => import("./p20307pc3.js"),
  P20302PC3: () => import("./p20302pc3.js"),
  P20328: () => import("./p20328.js"),
  P20326: () => import("./p20326.js"),
  P20327: () => import("./p20327.js"),
  P20329: () => import("./p20329.js"),
  P20331PC6: () => import("./p20331pc6.js"),
  P35067: () => import("./p35067.js"),
};

// Keep the full room in the reflection even if an orbit cuts through a wall.
// A table must not reflect the inside of its own pedestal.
function reflections(renderer, scene, layout, own) {
  const { furniture, frames, closest } = layout;
  const shiny = new Set();
  furniture.traverse(({ material }) => {
    if (material && (material.metalness > .5 || material.transparent)) shiny.add(material);
  });
  const primary = furniture.children[0];
  const table = closest && frames.companion.max.y < .65 ? closest : primary;
  const box = table === primary ? frames.primary : frames.companion;
  const probe = box.getCenter(new T.Vector3());
  probe.y = Math.min(.72, box.max.y * .83);
  const capture = liveEnvironment(renderer, scene, table, probe.toArray(), own);
  return (evening) => {
    if (!shiny.size) return;
    const texture = capture(evening);
    for (const material of shiny) material.envMap = texture;
  };
}

// Fetch only on entry, in parallel with the selected model. A slow or
// unavailable lighting asset must not take away the interactive tour.
async function visibilityFor(sku, signal) {
  try {
    const response = await fetch("/room/visibility/" + sku + ".bin", {
      signal: AbortSignal.any([signal, AbortSignal.timeout(1800)]),
    });
    if (response.ok) return new Uint8Array(await response.arrayBuffer());
  } catch {
    // The live contact pass and direct lighting work independently.
  }
}

export async function mountStudy(canvas, study, initial, signal, failed, markers = {}) {
  const sku = study.design.sku;
  const [model, visibility] = await Promise.all([models[sku](), visibilityFor(sku, signal)]);
  if (signal.aborted) return;
  const renderer = new T.WebGLRenderer({ canvas, antialias: true, alpha: false });
  const scene = new T.Scene();
  const { own, release } = sceneResources(renderer, scene);
  let frame = 0, settle, observer;
  signal.addEventListener("abort", () => {
    cancelAnimationFrame(frame);
    clearTimeout(settle);
    observer?.disconnect();
    release();
    renderer.dispose();
    // React can restart effects on a connected canvas. Losing that context
    // would leave the next renderer with an unusable WebGL handle.
    if (!canvas.isConnected) renderer.forceContextLoss();
  }, { once: true });
  canvas.addEventListener("webglcontextlost", failed, { signal });
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.02;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFShadowMap;
  renderer.shadowMap.autoUpdate = false;
  renderer.shadowMap.needsUpdate = true;
  scene.background = new T.Color("#ede6d9");
  scene.environmentIntensity = .28;

  const k = kit(materials());
  const layout = arrange(k, model, study, contact(k, scene), visibility);
  const box = layout.frames.room;
  scene.add(layout.furniture);
  const cutaway = interior(k, scene, study.design, box.getSize(new T.Vector3()), box.getCenter(new T.Vector3()), layout.frames);
  const { pins, preset } = viewpoints(study.design, layout);
  const camera = new T.PerspectiveCamera(42, 1, .035, 65);
  const plan = new T.OrthographicCamera(-1, 1, 1, -1, .1, 25);
  plan.up.set(0, 0, -1);
  const reflect = reflections(renderer, scene, layout, own);
  const shade = contactPass(renderer, scene, own);
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  let width, height, pose, tween, view = initial, detail = false;

  function project(active) {
    const placed = [];
    for (const [id, button] of Object.entries(markers)) {
      if (!button || !pins[id]) continue;
      const p = pins[id].clone().project(active);
      const x = (1 + p.x) * width / 2, y = (1 - p.y) * height / 2;
      button.hidden = Math.abs(p.z) > 1 || x < 22 || x > width - 22 || y < 54 || y > height - 64
        || placed.some(([u, v]) => Math.hypot(u - x, v - y) < 44);
      if (button.hidden) continue;
      button.style.left = x + "px";
      button.style.top = y + "px";
      placed.push([x, y]);
    }
  }

  function draw(final = true) {
    const overhead = view === "plan";
    const active = overhead ? plan : camera;
    if (overhead) {
      plan.top = pose.span / 2;
      plan.bottom = -plan.top;
      plan.right = plan.top * camera.aspect;
      plan.left = -plan.right;
      plan.position.copy(pose.target).setY(12);
    } else {
      camera.fov = pose.fov;
      camera.position.copy(pose.target).addScaledVector(direction(pose), pose.distance);
    }
    active.updateProjectionMatrix();
    active.lookAt(pose.target);
    cutaway(active.position, overhead, detail);
    renderer.render(scene, active);
    if (final && !overhead) shade(active);
    project(active);
  }

  function animate(now) {
    frame = 0;
    if (signal.aborted) return;
    if (tween) {
      const { from, to, start } = tween;
      const t = T.MathUtils.smoothstep(now - start, 0, 510);
      pose.target.lerpVectors(from.target, to.target, t);
      for (const key of ["yaw", "elevation", "distance", "fov"]) {
        pose[key] = T.MathUtils.lerp(from[key], to[key], t);
      }
      if (t < 1) frame = requestAnimationFrame(animate);
      else tween = undefined;
    }
    try {
      draw(!frame && !settle);
    } catch (error) {
      failed(error);
    }
  }

  function queue() {
    if (!frame && !signal.aborted) frame = requestAnimationFrame(animate);
  }

  function focus(next, close = false, smooth = true) {
    clearTimeout(settle);
    settle = undefined;
    const dest = preset(next, camera.aspect, close);
    tween = undefined;
    if (smooth && pose && !pose.span && !dest.span && !reduced.matches) {
      const turn = dest.yaw - pose.yaw;
      dest.yaw = pose.yaw + Math.atan2(Math.sin(turn), Math.cos(turn));
      tween = { from: { ...pose, target: pose.target.clone() }, to: dest, start: performance.now() };
    } else pose = dest;
    view = next;
    detail = close;
    queue();
  }

  function move() {
    tween = undefined;
    clearTimeout(settle);
    // Keep fine contact shading on the settled view without a depth pass on
    // every pointer update. There is no render loop while the room is idle.
    settle = setTimeout(() => { settle = undefined; queue(); }, 135);
    queue();
  }

  function orbit(dx, dy) {
    if (view === "plan") {
      // Keep at least part of the arrangement in view during a long drag.
      pose.target.x = T.MathUtils.clamp(pose.target.x + dx * pose.span * .24, box.min.x, box.max.x);
      pose.target.z = T.MathUtils.clamp(pose.target.z - dy * pose.span * .32, box.min.z, box.max.z);
    } else {
      pose.yaw += dx;
      pose.elevation = T.MathUtils.clamp(pose.elevation + dy, .04, 1.53);
    }
    move();
  }

  function zoom(factor) {
    if (view === "plan") {
      const fitted = preset("plan", camera.aspect).span;
      // The floor is 30 m across. Leave room to pan to every outer piece.
      const limit = Math.min(fitted * 1.65, 24 / Math.max(1, camera.aspect));
      pose.span = T.MathUtils.clamp(pose.span * factor, .8, Math.max(fitted, limit));
    } else pose.distance = T.MathUtils.clamp(pose.distance * factor, .48, 18);
    move();
  }

  function resize() {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h || (w === width && h === height)) return;
    width = w;
    height = h;
    renderer.setPixelRatio(Math.min(2, Math.max(1.35, window.devicePixelRatio), Math.sqrt(3300000 / (w * h))));
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    focus(view, detail, false);
  }

  function lights(evening) {
    try {
      cutaway(box.getCenter(new T.Vector3()));
      cutaway.lights(evening);
      reflect(evening);
      queue();
    } catch (error) {
      failed(error);
    }
  }

  // Populate the fixed shadow map before temporarily hiding the reflective piece.
  cutaway.lights(false);
  renderer.setSize(2, 2, false);
  renderer.render(scene, camera);
  reflect(false);
  resize();
  observer = new ResizeObserver(resize);
  observer.observe(canvas);
  gestures(canvas, signal, orbit, zoom);
  cancelAnimationFrame(frame);
  frame = 0;
  if (pose) draw();
  return { focus, orbit, zoom, lights, baked: layout.baked };
}
