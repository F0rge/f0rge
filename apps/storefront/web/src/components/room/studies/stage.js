import * as T from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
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

function disposeScene(scene) {
  const resources = new Set();
  scene.traverse((part) => {
    if (part.isInstancedMesh) resources.add(part);
    if (part.geometry) resources.add(part.geometry);
    if (part.shadow) resources.add(part.shadow);
    if (part.material) {
      resources.add(part.material);
      for (const texture of Object.values(part.material)) {
        if (texture?.isTexture) resources.add(texture);
      }
    }
  });
  for (const item of resources) item.dispose();
}

// Fit the projected corners of the selected piece. This preserves the complete
// silhouette on narrow screens without making the room look like a fisheye.
function cameraFit(box, eye, aspect, fov, margin) {
  const vertical = Math.tan(T.MathUtils.degToRad(fov * .5));
  const across = new T.Vector3(eye.z, 0, -eye.x).normalize();
  const up = new T.Vector3().crossVectors(eye, across);
  const half = box.getSize(new T.Vector3()).multiplyScalar(.5);
  let distance = 0;
  for (const x of [-half.x,half.x]) for (const y of [-half.y,half.y]) for (const z of [-half.z,half.z]) {
    const point = new T.Vector3(x,y,z);
    const extent = Math.max(Math.abs(point.dot(across)) / aspect, Math.abs(point.dot(up)));
    distance = Math.max(distance, point.dot(eye) + margin * extent/vertical);
  }
  return distance;
}

export async function mountStudy(canvas, study, initial, signal, failed) {
  const model = await models[study.design.sku]();
  if (signal.aborted) return;
  const renderer = new T.WebGLRenderer({ canvas, antialias: true, alpha: false });
  const scene = new T.Scene();
  scene.background = new T.Color("#ede6d9");
  let envMap;
  let pending = 0;
  let observer;
  const dispose = () => {
    cancelAnimationFrame(pending);
    observer?.disconnect();
    disposeScene(scene);
    envMap?.dispose();
    renderer.dispose();
    renderer.forceContextLoss();
  };
  signal.addEventListener("abort", dispose, { once: true });
  canvas.addEventListener("webglcontextlost", failed, { signal });
  renderer.toneMapping = T.ACESFilmicToneMapping;
  renderer.toneMappingExposure = .92;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFShadowMap;
  renderer.shadowMap.autoUpdate = false;
  renderer.shadowMap.needsUpdate = true;

  const environment = new RoomEnvironment();
  const pmrem = new T.PMREMGenerator(renderer);
  envMap = pmrem.fromScene(environment, .025);
  pmrem.dispose();
  environment.dispose();
  scene.environment = envMap.texture;
  scene.environmentIntensity = .28;

  const k = kit(materials());
  const { furniture, frames, facing } = arrange(k, model, study, contact(k,scene));
  scene.add(furniture);
  const cutaway = interior(k, scene, study.design, frames.room.getSize(new T.Vector3()));
  const camera = new T.PerspectiveCamera(42, 1, .035, 65);
  const target = new T.Vector3();
  const { design } = study;
  const dining = design.type === "dining" || design.type === "round";
  const sign = Number(design.sku.slice(1,6)) % 2 ? 1 : -1;
  let angle, elevation, distance, current;
  function direction() {
    return new T.Vector3().setFromSphericalCoords(1, Math.PI/2 - elevation, angle);
  }
  function draw() {
    pending = 0;
    camera.position.copy(direction()).multiplyScalar(distance).add(target);
    camera.lookAt(target);
    cutaway(camera.position);
    renderer.render(scene, camera);
  }
  function queue() {
    if (!pending && !signal.aborted) pending = requestAnimationFrame(draw);
  }
  function focus(view) {
    current = view;
    const frame = frames[view] ?? frames.room;
    const detail = view === "companion";
    const plan = view === "plan";
    angle = plan ? 0 : detail ? facing + (dining ? 2.15 : .47) : sign * (dining ? .49 : .29);
    elevation = plan ? 1.565 : detail ? .35 : dining ? .37 : design.type === "bed" ? .19 : .25;
    frame.getCenter(target);
    const margin = view === "room" ? camera.aspect < 1 ? 1.07 : 1.19 : 1.12;
    distance = cameraFit(frame, direction(), camera.aspect, camera.fov, margin);
    queue();
  }
  let width, height;
  function resize() {
    const w = canvas.clientWidth, h = canvas.clientHeight;
    if (!w || !h || (w === width && h === height)) return;
    width = w;
    height = h;
    renderer.setPixelRatio(Math.min(2, Math.max(1.35, window.devicePixelRatio), 2880 / Math.max(w,h)));
    renderer.setSize(w,h,false);
    camera.aspect = w / h;
    camera.fov = Math.min(66, Math.max(37, 46 / camera.aspect));
    camera.updateProjectionMatrix();
    if (current) focus(current);
  }
  resize();
  focus(initial);
  observer = new ResizeObserver(resize);
  observer.observe(canvas);
  let start;
  canvas.addEventListener("pointerdown", (e) => {
    if (!e.isPrimary) return;
    canvas.setPointerCapture(e.pointerId);
    start = { x: e.clientX, y: e.clientY };
  }, { signal });
  canvas.addEventListener("pointermove", (e) => {
    if (!start || !canvas.hasPointerCapture(e.pointerId)) return;
    orbit((start.x - e.clientX) * .007, (e.clientY - start.y) * .005);
    start = { x: e.clientX, y: e.clientY };
  }, { signal });
  canvas.addEventListener("lostpointercapture", () => { start = undefined; }, { signal });
  function orbit(dx,dy) {
    angle += dx;
    elevation = T.MathUtils.clamp(elevation + dy, .04, 1.565);
    queue();
  }
  function zoom(factor) {
    distance = T.MathUtils.clamp(distance * factor, .65, 14);
    queue();
  }
  cancelAnimationFrame(pending);
  draw();
  return { focus, orbit, zoom };
}
