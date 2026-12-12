import * as T from "three";
import { placement } from "./interior.js";
import { prepareScene } from "./scene.js";

// Only the host owns navigation. The iframe isolates camera gestures, document
// styles and keyboard shortcuts from the shop and can be discarded as a unit.
export async function mountRoom(document, options) {
  const { fine, signal, saved, entry, listings, visit, onFallback, onDialog } = options;
  const win = document.defaultView;
  const $ = (q) => document.querySelector(q),
    all = (q) => [...document.querySelectorAll(q)];
  const icons = {
    gallery: "M3 5h18v14H3z M3 16l5-5 4 4 3-3 6 6 M17 9a1.5 1.5 0 1 1-3 0 1.5 1.5 0 1 1 3 0",
    sun: "M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5 M17 12a5 5 0 1 1-10 0a5 5 0 1 1 10 0",
    moon: "M20 15a9 9 0 0 1-11-11 9 9 0 1 0 11 11z",
    help: "M21 12a9 9 0 1 1-18 0a9 9 0 1 1 18 0 M9.6 9a2.5 2.5 0 1 1 3.65 2.2Q12 12 12 13.5 M12 16.8v.15",
    expand: "M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5",
    room: "M12 2 3 7v10l9 5 9-5V7z M3 7l9 5 9-5M12 12v10",
    plan: "M3 3h18v18H3z M9 3v10H3m12 0h6M9 18v3",
    pieces: "M3 4h6v6H3z M15 4h6v6h-6z M3 15h6v6H3z M15 15h6v6h-6z",
    marker: "M2 12Q12 -3 22 12Q12 27 2 12z M15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
    minus: "M5 12h14",
    plus: "M5 12h14M12 5v14",
    reset: "M4 11a8 8 0 1 1 1.4 6M4 5v6h6",
    left: "M15 5l-7 7 7 7",
    right: "M9 5l7 7-7 7",
    close: "M5 5l14 14M5 19 19 5",
    link: "M5 19 19 5M6 5h13v13",
  };
  for (const el of all("[data-icon]")) {
    el.insertAdjacentHTML(
      "afterbegin",
      '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="' + icons[el.dataset.icon] + '"/></svg>',
    );
  }
  const products = {
    delphine: {
      name: "Delphine Sofa",
      finish: "Grey leather with warm wood accents",
      studies: [
        ["Seams", 0.56, 0.425, 0.975, -0.72, 0.495, -0.674],
        ["Shelving", -0.53, 0.3, 0.83, -2.16, 0.313, 1.37],
      ],
      pin: [1.51, 0.467, 0.24],
    },
    kinita: {
      name: "Kinita Coffee Table",
      finish: "Clear glass and silver stainless steel",
      studies: [
        ["Glass", 0.649, 0.336, 0.548, 0.304, 0.372, 0.604],
        ["Steel", -0.34, 0.245, 0.66, -0.316, 0.234, 0.666],
      ],
      pin: [-0.245, 0.338, 0.6],
    },
    biles: {
      name: "Biles Swivel Chair",
      finish: "Grey faux leather",
      studies: [
        ["Piping", 2.22, 0.335, 0.674, -1.19, 0.535, 2.31],
        ["Base", 1.308, 0.155, 0.458, -1.025, 0.128, 2.14],
      ],
      pin: [placement.biles[0], 0.518, placement.biles[2]],
    },
  };
  const ids = Object.keys(products),
    modes = ["room", "plan", "pieces"];
  const stage = $("#stage"),
    canvas = $("canvas"),
    detail = $("#detail"),
    pins = $("#pins"),
    status = $("#status");
  const mobile = win.matchMedia("(max-width:760px) and (orientation:portrait)");
  const reduced = win.matchMedia("(prefers-reduced-motion: reduce)");
  const clamp = T.MathUtils.clamp;
  let selected = entry.id,
    view = "room",
    evening = false,
    hidePins = false,
    activePhoto = 1;
  const compact = win.matchMedia("(max-width:760px), (max-height:550px) and (orientation:landscape)");
  function placeGuide() {
    const guide = $("#guide");
    guide.classList.toggle("pill", !compact.matches);
    $(compact.matches ? "#tools" : "#utilities").append(guide);
  }
  placeGuide();
  compact.addEventListener("change", placeGuide, { signal });
  if (entry.notice) {
    const label = document.createElement("p");
    label.id = "shown";
    label.textContent = entry.notice;
    $("header").append(label);
  }
  function productLink(a, id) {
    const listing = listings[id];
    const back = id === entry.id;
    a.hidden = !back && !listing;
    a.href = back ? "#" : (listing?.href ?? "#");
    a.onclick = (e) => {
      e.preventDefault();
      visit(back ? undefined : listing.href);
    };
  }
  function fallback() {
    if (signal.aborted) return;
    onFallback();
    if (fine) return;
    stage.hidden = true;
    detail.hidden = true;
    $("#loading").hidden = true;
    const box = $("#fallback");
    if (!box.hidden) return;
    box.hidden = false;
    for (const id of ids) {
      const a = document.createElement("a"),
        img = document.createElement("img");
      if (!listings[id] && id !== entry.id) continue;
      productLink(a, id);
      img.src = listings[id]?.photos[3] || "/room/Delphine-window.webp";
      img.alt = products[id].name + " in the original setting";
      a.append(img, products[id].name + " ↗");
      box.append(a);
    }
    if (!$("dialog[open]")) $("#fallbackGallery").click();
  }
  function photograph(index) {
    activePhoto = index;
    const img = $("#photo");
    const photo = listings[selected]?.photos[[0, 3, 4, 5][index]];
    $("#enlarge").hidden = !photo;
    if (photo) img.src = photo;
    else img.removeAttribute("src");
    img.alt =
      products[selected].name +
      " · " +
      (["studio photograph", "original setting photograph"][index] ??
        products[selected].studies[index - 2][0] + " close-up");
    all("[data-photo]").forEach((b) => b.setAttribute("aria-pressed", +b.dataset.photo === index));
  }
  function showDetails() {
    const product = products[selected];
    $("#counter").textContent = "Piece 0" + (ids.indexOf(selected) + 1) + " / 03";
    $("#name").textContent = product.name;
    $("#finish").textContent = product.finish;
    const listing = listings[selected];
    const measured = listing?.measurements.every(Boolean);
    $("dl").hidden = !measured;
    if (measured) all("dd").forEach((el, i) => (el.textContent = listing.measurements[i]));
    $("#note").textContent = measured
      ? "Published dimensions. Shape and finish are approximated in 3D."
      : "The model is illustrative. Confirm measurements before ordering.";
    const link = $("#product");
    productLink(link, selected);
    $("#product span").textContent = selected === entry.id ? "Back to product" : "View product";
    $("#product strong").textContent = selected === entry.id && entry.notice ? "" : (listing?.price ?? "");
    product.studies.forEach(([label], i) => {
      const button = $('[data-photo="' + (i + 2) + '"]');
      button.textContent = label;
      button.title = "Inspect " + label.toLowerCase() + " in 3D";
    });
    photograph(activePhoto);
    detail.scrollTop = 0;
    status.textContent = product.name + " selected";
  }

  $("#enlarge").onclick = () => {
    const img = $("#lightbox img");
    img.src = $("#photo").src;
    img.alt = $("#photo").alt;
    $("#lightbox").showModal();
  };
  $("#guide").onclick = () => $("#help").showModal();
  const stills = $("#stills");
  const angles = [
    ["Delphine-window", "By the window", "kinita", 1],
    ["Delphine-II", "The Delphine lounge"],
    ["Delphine-stitching", "Delphine · Seat seams", "delphine", 2],
    ["Delphine-walnut", "Delphine · Wood grain", "delphine", 3],
    ["Biles-piping", "Biles · Piped edge", "biles", 2],
    ["Kinita-glass", "Kinita · Glass and steel", "kinita", 2],
  ];
  let currentShot = 0;
  {
    const picture = $("#stills img");
    function display(index) {
      currentShot = (index + angles.length) % angles.length;
      const [file, label] = angles[currentShot];
      picture.src = "/room/" + file + ".webp";
      picture.alt = label + " in daylight";
      $("#shotTitle").textContent = label;
      $("#shotIndex").textContent = "Daylight render 0" + (currentShot + 1) + " / 0" + angles.length;
    }
    $("#gallery").hidden = $("#fallbackGallery").hidden = false;
    $("#gallery").onclick = $("#fallbackGallery").onclick = () => {
      const exact = angles.findIndex(([, , id, photo]) => id === selected && photo === activePhoto);
      const first = angles.findIndex(([, , id]) => id === selected);
      display(stage.hidden ? 0 : view === "pieces" ? (exact >= 0 ? exact : first) : view === "plan" ? 1 : 0);
      $("#visitShot").hidden = stage.hidden;
      stills.showModal();
    };
    $("#backShot").onclick = () => display(currentShot - 1);
    $("#nextShot").onclick = () => display(currentShot + 1);
    stills.onkeydown = (e) => {
      if (["ArrowLeft", "ArrowRight"].includes(e.key)) {
        e.preventDefault();
        display(currentShot + (e.key === "ArrowRight" ? 1 : -1));
      }
    };
    let startX;
    picture.ontouchstart = (e) => {
      startX = e.touches.length === 1 ? e.touches[0].clientX : null;
    };
    picture.ontouchend = (e) => {
      if (startX === null || e.touches.length) return;
      const dx = e.changedTouches[0].clientX - startX;
      if (Math.abs(dx) > 40) display(currentShot - Math.sign(dx));
      startX = null;
    };
  }
  for (const dialog of all("dialog")) {
    dialog.addEventListener("toggle", () => onDialog(Boolean($("dialog[open]"))));
    dialog.querySelector(".dismiss").onclick = () => dialog.close();
    dialog.onclick = (e) => {
      if (e.target === dialog) dialog.close();
    };
  }
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !$("dialog[open]") && (view === "room" || stage.hidden)) {
      event.preventDefault();
      visit();
    }
  });
  async function main() {
    const context = canvas.getContext("webgl2", { antialias: true, alpha: false });
    if (!context) return fallback();
    canvas.addEventListener("webglcontextlost", fallback, { signal });
    const renderer = new T.WebGLRenderer({ canvas, context, antialias: true });
    const scene = new T.Scene(),
      camera = new T.PerspectiveCamera(42, 1, 0.038, 65);
    const plan = new T.OrthographicCamera(-1, 1, 1, -1, 0.1, 22);
    scene.background = new T.Color("#cab59d");
    let resources;
    signal.addEventListener(
      "abort",
      () => {
        resources?.dispose();
        renderer.dispose();
        if (!context.isContextLost()) context.getExtension("WEBGL_lose_context")?.loseContext();
      },
      { once: true },
    );
    resources = await prepareScene(renderer, scene, camera, fine, signal);
    if (signal.aborted) {
      resources.dispose();
      return;
    }
    const { items, cut, lights, reflect, shade, quality, sconces } = resources;
    document.body.dataset.mode = fine ? "fine" : "smooth";
    const picking = new T.Raycaster(),
      pointer = new T.Vector2();
    const pinNodes = all("[data-id]");
    let width,
      height,
      aspect,
      pose,
      start,
      end,
      started = 0,
      frame = 0,
      lastRoom,
      returnView = "room";
    let panX = 0,
      panZ = 0,
      scale = 1,
      span = 1;
    const gestures = new Map();
    // Render the complete shell into the fixed shadow map before cutting a wall away.
    lights(false);
    if (!fine) {
      reflect(camera, false, false, false);
      // Queue all material programs together, then yield before the first upload.
      renderer.compile(scene, camera);
      await new Promise(requestAnimationFrame);
      if (signal.aborted) return;
      // Only populate the fixed shadow map here. Cull the colour pass.
      camera.position.set(0, 0, -50);
      camera.updateMatrixWorld();
    }
    renderer.setSize(2, 2, false);
    renderer.render(scene, camera);
    function preset() {
      const a = aspect;
      // yaw, elevation, distance, target x/y/z. Keep chair and table in context.
      const extra = Math.max(1, 1.52 / a);
      if (view === "pieces" && activePhoto >= 2) {
        const [, yaw, angle, dist, x, y, z] = products[selected].studies[activePhoto - 2];
        return [yaw, angle, dist * Math.max(1, 1.04 / a), x, y, z];
      }
      if (view === "pieces" && selected === "biles")
        return [2.41, 0.349, 1.93 * Math.max(1, 0.9 / a), -1.36, 0.44, 2.14];
      if (view === "pieces" && selected === "kinita")
        return [0.397, 0.402, 1.82 * Math.max(1, 1.16 / a), -0.245, 0.315, 0.38];
      if (view === "pieces") return [0.49, 0.53, 5.64 * extra, 0, 0.47, -0.12];
      if (a < 0.83) return [0.085, 0.595, 6.1 * extra * 0.56, 0, 0.44, 0.36];
      return [-0.105, 0.3, 5.855 * extra, 0, 0.66, 0.242];
    }
    function applyCamera() {
      const [a, e, r, x, y, z] = pose;
      const radius = r * Math.cos(e);
      camera.position.set(x + Math.sin(a) * radius, y + Math.sin(e) * r, z + Math.cos(a) * radius);
      camera.lookAt(x, y, z);
      camera.updateMatrixWorld();
      if (view === "plan") {
        span = Math.max(6.7, 6.48 / aspect) / scale;
        plan.left = (-aspect * span) / 2;
        plan.right = -plan.left;
        plan.top = span / 2;
        plan.bottom = -plan.top;
        plan.up.set(0, 0, -1);
        plan.position.set(panX, 10, 0.57 + panZ);
        plan.lookAt(panX, 0, 0.57 + panZ);
        plan.updateProjectionMatrix();
        plan.updateMatrixWorld();
        return plan;
      }
      return camera;
    }
    function project(v, cam) {
      const p = new T.Vector3(...v).project(cam);
      return [((p.x + 1) * width) / 2, ((1 - p.y) * height) / 2, p.z];
    }
    function place(el, x, y) {
      el.style.left = x.toFixed(2) + "px";
      el.style.top = y.toFixed(2) + "px";
    }
    function labels(cam) {
      const overhead = view === "plan";
      const occupied = [];
      pins.hidden = hidePins || view === "pieces";
      if (!pins.hidden)
        for (const b of pinNodes) {
          const id = b.dataset.id;
          const pt = overhead
            ? { delphine: [1.61, 0, 0.02], kinita: [-0.245, 0, 0.38], biles: products.biles.pin }[id]
            : products[id].pin;
          const [x, y, z] = project(pt, cam);
          b.hidden =
            z > 1 ||
            z < -1 ||
            x < 21 ||
            x > width - 21 ||
            y < 54 ||
            y > height - 71 ||
            occupied.some(([u, v]) => Math.hypot(u - x, v - y) < 43);
          if (!b.hidden) {
            place(b, x, y);
            b.firstElementChild.style.left = 23 + clamp(x, 89, width - 89) - x + "px";
            occupied.push([x, y]);
          }
        }
      if (overhead) {
        for (const [id, x, z, w] of [
          ["sofaSize", 0, -1.7, 4.7],
          ["tableSize", -0.245, 0.946, 1.2],
          ["seatSize", -1.36, 2.829, 0.88],
        ]) {
          const el = $("#" + id),
            [u, v] = project([x, 0, z], cam);
          place(el, u, v);
          el.style.width = (w * height) / span + "px";
        }
      }
    }
    function render(final = true) {
      const cam = applyCamera();
      quality(width, height, final, view === "pieces" && activePhoto >= 2);
      reflect(cam, evening, view === "plan", final);
      cut(cam, view === "plan");
      for (const [lamp, wall] of sconces)
        lamp.intensity = wall.visible && view !== "plan" ? (evening ? 1.37 : 0.46) : 0;
      renderer.render(scene, cam);
      if (final && cam === camera) shade(camera);
      labels(cam);
    }
    let settleTimer,
      interactive = false;
    function animate(now) {
      frame = 0;
      if (end) {
        const t = clamp((now - started) / 600, 0, 1);
        pose = start.map((v, i) => T.MathUtils.lerp(v, end[i], t * t * (3 - 2 * t)));
        // Rise over the seats while moving between distant details.
        if (Math.max(start[2], end[2]) < 2 && Math.hypot(start[3] - end[3], start[5] - end[5]) > 1)
          pose[4] += 0.83 * Math.sin(t * Math.PI) ** 2;
        if (t < 1) frame = requestAnimationFrame(animate);
        else end = null;
      }
      clearTimeout(settleTimer);
      render(!frame && !interactive);
      if (!frame && interactive) {
        // Wheel and pinch events can straddle frames. Pay for fine contact
        // shadows and glass only once after the whole gesture.
        settleTimer = setTimeout(() => {
          interactive = false;
          if (!frame && stage.clientWidth) render();
        }, 145);
      }
    }
    function change(keepMotion = false, moving = false) {
      interactive = moving;
      clearTimeout(settleTimer);
      if (!keepMotion) end = null;
      if (!frame) frame = requestAnimationFrame(animate);
    }
    function move(dest, smooth) {
      if (!smooth || reduced.matches || !pose) {
        pose = dest;
        change();
        return;
      }
      interactive = false;
      clearTimeout(settleTimer);
      start = pose.slice();
      start[0] = dest[0] + Math.atan2(Math.sin(start[0] - dest[0]), Math.cos(start[0] - dest[0]));
      end = dest;
      started = performance.now();
      if (!frame) frame = requestAnimationFrame(animate);
    }
    function size() {
      width = stage.clientWidth;
      height = stage.clientHeight;
      aspect = width / height;
      camera.aspect = aspect;
      camera.fov = view === "room" && aspect < 0.83 ? 68 : 42;
      camera.updateProjectionMatrix();
      $("#hint").innerHTML = mobile.matches
        ? "Drag to orbit · Pinch to zoom · Tap a +"
        : "Drag to orbit · Scroll to zoom<br>Choose a + to see the piece";
    }
    function switchView(mode, id = selected, initial = false, photo) {
      const previous = view;
      if (previous === "room" && pose) lastRoom = pose.slice();
      if (mode === "pieces" && previous !== "pieces") returnView = previous;
      view = mode;
      if (photo !== undefined) activePhoto = photo;
      else if (previous !== "pieces" || selected !== id) activePhoto = 1;
      selected = id;
      document.body.dataset.view = view;
      detail.hidden = view !== "pieces";
      $("#measures").hidden = view !== "plan";
      $("#hint").hidden = view !== "room";
      $("#markers").hidden = view === "pieces";
      for (const b of all("button[data-view]")) b.setAttribute("aria-pressed", view === b.dataset.view);
      if (view === "pieces") showDetails();
      else status.textContent = view === "room" ? "Room view" : "Overhead floor plan";
      size();
      if (view === "plan" && previous === "plan") {
        panX = panZ = 0;
        scale = 1;
      }
      const restore = view === "room" && previous !== "room" && lastRoom;
      move(
        restore ? lastRoom.slice() : preset(),
        !initial && previous !== "plan" && view !== "plan" && previous !== view,
      );
    }
    function reset() {
      scale = 1;
      panX = panZ = 0;
      move(preset(), view !== "plan");
      status.textContent = "Camera reset";
    }
    function zoom(factor) {
      if (view === "plan") scale = clamp(scale * factor, 0.83, 2.5);
      else {
        const min =
          view === "pieces" && activePhoto >= 2
            ? preset()[2] * 0.58
            : view === "pieces" && selected !== "delphine"
              ? 0.72
              : 1.55;
        pose[2] = clamp(pose[2] / factor, min, preset()[2] * 1.55);
      }
      change(false, true);
    }
    function drag(dx, dy) {
      if (view === "plan") {
        panX = clamp(panX - (dx * span) / height, -2.36, 2.36);
        panZ = clamp(panZ - (dy * span) / height, -2.28, 2.28);
      } else {
        pose[0] -= (dx * 4) / width;
        pose[1] = clamp(pose[1] + (dy * 2.35) / height, 0.105, 1.49);
        if (view === "pieces" && activePhoto >= 2) {
          const [yaw, pitch] = preset();
          pose[0] = clamp(pose[0], yaw - 0.5, yaw + 0.5);
          pose[1] = clamp(pose[1], pitch - 0.14, pitch + 0.18);
        }
      }
      change(false, true);
    }
    function choose(id) {
      switchView("pieces", id);
      $("#name").focus({ preventScroll: true });
    }
    function step(dir) {
      if (view === "pieces") switchView("pieces", ids[(ids.indexOf(selected) + dir + 3) % 3]);
      else switchView(modes[(modes.indexOf(view) + dir + 3) % 3]);
    }
    function close() {
      switchView(returnView);
      canvas.focus({ preventScroll: true });
    }
    $("#visitShot").onclick = () => {
      const [, , id, photo] = angles[currentShot];
      stills.close();
      if (currentShot === 0) {
        switchView("room");
        move([-0.8, 0.276, 2.245, -0.22, 0.49, 0.31], false);
        canvas.focus({ preventScroll: true });
      } else if (id) {
        switchView("pieces", id, false, photo);
        $("#name").focus({ preventScroll: true });
      } else {
        switchView("room");
        reset();
        canvas.focus({ preventScroll: true });
      }
    };
    function light(next, initial = false) {
      evening = next;
      lights(next);
      cut({ position: new T.Vector3(0, 1, 0) }, false);
      $("#day").setAttribute("aria-pressed", !evening);
      $("#evening").setAttribute("aria-pressed", evening);
      if (!initial) {
        change(true);
      }
    }
    function pick(x, y) {
      const cam = view === "plan" ? plan : camera;
      pointer.set((x / width) * 2 - 1, 1 - (y / height) * 2);
      picking.setFromCamera(pointer, cam);
      const hit = picking.intersectObjects(Object.values(items), true)[0];
      if (hit) {
        const id = ids.find((k) => items[k] === hit.object.parent);
        if (id && !(view === "pieces" && id === selected)) choose(id);
      }
    }
    const distance = () => {
      const [a, b] = [...gestures.values()];
      return Math.hypot(a.x - b.x, a.y - b.y);
    };
    let motion = false;
    canvas.onpointerdown = (e) => {
      if (e.button !== 0) return;
      if (gestures.size === 0) motion = false;
      else motion = true;
      gestures.set(e.pointerId, { x: e.clientX, y: e.clientY });
      canvas.setPointerCapture(e.pointerId);
    };
    canvas.onpointermove = (e) => {
      const point = gestures.get(e.pointerId);
      if (!point) return;
      const dx = e.clientX - point.x,
        dy = e.clientY - point.y;
      if (!motion && Math.hypot(dx, dy) < 4) return;
      motion = true;
      const before = gestures.size === 2 ? distance() : 0;
      point.x = e.clientX;
      point.y = e.clientY;
      if (before > 2) zoom(distance() / before);
      if (gestures.size === 1) drag(dx, dy);
    };
    canvas.onpointerup =
      canvas.onpointercancel =
      canvas.onlostpointercapture =
        (e) => {
          if (!gestures.delete(e.pointerId)) return;
          if (!motion && e.type === "pointerup") pick(e.clientX, e.clientY);
          else if (!gestures.size && motion && interactive) change(false, true);
        };
    canvas.addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        zoom(Math.exp(-clamp(e.deltaY * (e.deltaMode === 1 ? 16 : 1), -180, 180) * 0.0019));
      },
      { passive: false },
    );
    for (const b of all("[data-photo]"))
      b.onclick = () => {
        const old = activePhoto;
        photograph(+b.dataset.photo);
        if (old >= 2 || activePhoto >= 2) move(preset(), true);
      };
    for (const b of pinNodes) b.onclick = () => choose(b.dataset.id);
    for (const b of all("button[data-view]")) b.onclick = () => switchView(b.dataset.view);
    $("#prev").onclick = () => step(-1);
    $("#next").onclick = () => step(1);
    $("#close").onclick = close;
    $("#in").onclick = () => zoom(1.2);
    $("#out").onclick = () => zoom(1 / 1.2);
    $("#home").onclick = reset;
    $("#day").onclick = () => light(false);
    $("#evening").onclick = () => light(true);
    $("#markers").onclick = () => {
      hidePins = !hidePins;
      const b = $("#markers");
      b.title = hidePins ? "Show product pins" : "Hide product pins";
      b.setAttribute("aria-label", b.title);
      b.setAttribute("aria-pressed", hidePins);
      change(true);
    };
    document.addEventListener("keydown", (e) => {
      if (
        e.ctrlKey ||
        e.altKey ||
        e.metaKey ||
        $("dialog[open]") ||
        e.target.matches("input,textarea,[contenteditable]")
      )
        return;
      const action = {
        0: reset,
        "+": () => zoom(1.2),
        "=": () => zoom(1.2),
        "-": () => zoom(1 / 1.2),
        arrowright: () => step(1),
        arrowleft: () => step(-1),
        w: () => drag(0, 42),
        s: () => drag(0, -42),
        a: () => drag(48, 0),
        d: () => drag(-48, 0),
        escape: () => {
          if (view === "pieces") close();
          else if (view === "plan") switchView("room");
        },
      }[e.key.toLowerCase()];
      if (action) {
        e.preventDefault();
        action();
      }
    });
    function snapshot(still) {
      if (still) {
        // Read the canvas in the very same frame. No persistent WebGL backbuffer.
        render();
        still.width = stage.parentElement.clientWidth;
        still.height = stage.parentElement.clientHeight;
        const ctx = still.getContext("2d");
        ctx.fillStyle = "#f8f6f1";
        ctx.fillRect(0, 0, still.width, still.height);
        ctx.drawImage(canvas, 0, 0, width, height);
      }
      return {
        view,
        selected,
        activePhoto,
        evening,
        hidePins,
        pose: (end || pose).slice(),
        lastRoom: lastRoom?.slice(),
        returnView,
        scale,
        panX,
        panZ,
        scroll: $(".study").scrollTop,
      };
    }
    if (saved) {
      light(saved.evening, true);
      switchView(saved.view, saved.selected, true, saved.activePhoto);
      ({ lastRoom, returnView, pose, scale, panX, panZ } = saved);
      if (saved.hidePins) $("#markers").click();
      $(".study").scrollTop = saved.scroll;
    } else {
      light(false, true);
      switchView("room", entry.id, true);
    }
    const resize = new ResizeObserver(() => {
      if (!stage.clientWidth || !stage.clientHeight) return;
      if (width === stage.clientWidth && height === stage.clientHeight) return;
      size();
      lastRoom = null;
      reset();
    });
    resize.observe(stage);
    signal.addEventListener(
      "abort",
      () => {
        resize.disconnect();
        clearTimeout(settleTimer);
        cancelAnimationFrame(frame);
      },
      { once: true },
    );
    cancelAnimationFrame(frame);
    frame = 0;
    render();
    document.body.dataset.ready = "true";
    $("#loading").hidden = true;
    return snapshot;
  }
  return main().catch((error) => {
    if (!signal.aborted) {
      console.warn("Room unavailable", error);
      fallback();
    }
  });
}
