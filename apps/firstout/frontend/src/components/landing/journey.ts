import { mountCharacter } from "./art/original";

type Point = { x: number; y: number; w: number; face: number };
type Flight = {
  from: Point;
  here: Point;
  dest: HTMLElement;
  started: number;
  prep: number;
  duration: number;
  dir: number;
  apex: number;
  local: boolean;
  startSolo: number;
  solo: number;
};
const clamp = (v: number, l: number, h: number) => Math.min(h, Math.max(l, v));
const smooth = (x: number) => x * x * (3 - 2 * x);

// The SVG lives inside a ledge when at rest. Only the flight uses fixed
// coordinates. All DOM nodes moved here belong to the animation, never React.
export function startJourney(root: HTMLElement) {
  const home = root.querySelector<HTMLElement>("#tag")!;
  const cube = document.createElement("span"),
    visual = document.createElement("span");
  cube.id = "traveller";
  visual.id = "tagVisual";
  cube.setAttribute("aria-hidden", "true");
  cube.append(visual);
  home.append(cube);
  const ink = mountCharacter(visual, { look: "ink", scene: "tag" });
  const parcel = mountCharacter(root.querySelector<HTMLElement>("#receipt")!, {
    look: "parcel",
    scene: "receipt",
  });
  // Detach the price tag and its gradient so both stay in the hero.
  const svg = visual.querySelector("svg")!;
  const label = svg.cloneNode(false) as SVGSVGElement;
  label.id = "priceTag";
  const defs = document.createElementNS("http://www.w3.org/2000/svg", "defs");
  defs.append(svg.querySelector('linearGradient[id$="tag"]')!);
  label.append(defs, svg.querySelector("[data-part=prop]")!);
  home.append(label);
  const wake = root.querySelector<SVGElement>(".jumpLines")!;
  const sticky = root.querySelector<HTMLElement>(".sticky")!;
  const media = matchMedia("(prefers-reduced-motion:reduce)");
  const enabled = () => root.classList.contains("following");
  const paused = () => root.classList.contains("quiet");
  const still = () => paused() || media.matches;
  const slot = (d: HTMLElement) => (d === home ? d : d.querySelector<HTMLElement>(".perch")!);
  const box = (d: HTMLElement): Point | null => {
    const n = slot(d);
    if (!n?.isConnected) return null;
    const r = n.getBoundingClientRect();
    return r.width
      ? {
          x: r.left + r.width * 0.5,
          y: r.top + r.height * 0.876,
          w: r.width,
          face: d.classList.contains("far") ? -1 : 1,
        }
      : null;
  };
  let dock = home,
    trip: Flight | null = null,
    frame = 0,
    last: Point | null = null,
    latest = false,
    requested: HTMLElement | null = null;

  // Prefer readable bubbles near the centre, with a bias toward the example
  // just clicked. Hysteresis keeps the guide from oscillating between shelves.
  function destination() {
    const homeBox = box(home);
    if (!enabled() || !homeBox) return home;
    const h = innerHeight,
      focus = clamp(h * 0.43, 150, 510);
    const prev = trip?.dest || dock;
    const tour = root.querySelector(".tour");
    if (scrollY <= Math.min(homeBox.w * 0.5, 132) * (prev === home ? 1 : 0.64) && !tour) return home;
    let best = home,
      high = Infinity;
    const navBox = sticky.getBoundingClientRect();
    for (const d of root.querySelectorAll<HTMLElement>("[data-place]")) {
      const p = box(d);
      if (!p || p.y < -260 || p.y > h + 300) continue;
      const block = d.closest(".chapter");
      const top = block && navBox.top <= 2 ? navBox.bottom : 0;
      const title = d.classList.contains("front") ? d.querySelector(".speech")! : d;
      const cut = top - Math.min(p.y - 0.82 * p.w, title.getBoundingClientRect().top + 8);
      let score = Math.abs(p.y - p.w * 0.26 - focus);
      if (cut > 0) score += 235 + cut * 7;
      if (p.y > h - 10) score += 110 + 5 * (p.y - h + 10);
      if (prev === d) score -= 43;
      if (d === requested && p.y < h + 8 && cut < 16) score -= 600;
      if (d === tour && p.y > 52) score -= 450;
      if (d.classList.contains("front") && p.y > 95 && p.y < h) score -= 140;
      if (
        d.classList.contains("answers") &&
        p.y > 85 &&
        p.y < h * 0.72 &&
        root.querySelector("details[open]")
      )
        score -= 190;
      if (
        d.classList.contains("finish") &&
        scrollY + innerHeight >= document.documentElement.scrollHeight - 4
      )
        score -= 720;
      if (d.classList.contains("review") && p.y > 140 && p.y < h * 0.72) score -= 52;
      if (block) {
        const upper = block.querySelector<HTMLElement>(".upper")!;
        if (d === upper && cut <= 0 && p.y < Math.max(h * 0.68, 430)) score -= 185;
        if (d !== upper && upper.getBoundingClientRect().top > top - 6) score += 270;
      }
      if (score < high) {
        high = score;
        best = d;
      }
    }
    return high === Infinity && prev.isConnected && box(prev) ? prev : best;
  }
  function land(d: HTMLElement, speak = true) {
    const target = slot(d);
    if (!target?.isConnected) return;
    if (dock !== d) dock.classList.remove("arrived");
    dock = d;
    trip = null;
    if (cube.parentElement !== target) target.append(cube);
    wake.style.opacity = "0";
    cube.style.cssText = "";
    cube.classList.remove("flying");
    ink.jump(d.classList.contains("far") ? -1 : 1, 0, 0, false);
    home.classList.toggle("away", d !== home);
    home.inert = d !== home;
    d.classList.add("arrived");
    if (d !== home && speak && !still()) ink.speak();
    last = box(d);
  }
  function launch(dest: HTMLElement, now: number, again = false) {
    const b = box(dest);
    if (!b) return;
    let a = trip?.here || box(dock);
    if (
      !a ||
      a.y < 0 ||
      a.y > innerHeight + 65 ||
      (!trip && last && Math.abs(last.y - a.y) > innerHeight * 0.45)
    )
      a = last || a;
    if (!a) {
      land(dest);
      return;
    }
    a = {
      ...a,
      x: clamp(a.x, 28, innerWidth - 28),
      y: clamp(a.y, Math.min(110, innerHeight * 0.26), innerHeight - 8),
    };
    a.y = Math.max(a.y, a.w * 0.84 + 6);
    const sideways = Math.abs(a.x - b.x),
      dist = Math.hypot(a.x - b.x, a.y - b.y);
    const local = again || dist < 52;
    const duration = local ? 274 : clamp(332 + dist * 0.23, 360, 625);
    const dir = Math.sign(b.x - a.x) || b.face;
    const apex = local ? 24 : clamp(76 + sideways * 0.118 + Math.abs(a.y - b.y) * 0.13, 92, 222);
    const prep = trip ? 0 : local ? 66 : 92;
    const startSolo = trip?.solo ?? (dock === home ? 0 : 1);
    trip = {
      from: a,
      here: a,
      dest,
      started: now,
      prep,
      duration,
      dir,
      apex,
      local,
      startSolo,
      solo: startSolo,
    };
    dock.classList.remove("arrived");
    if (dest !== home) {
      home.classList.add("away");
      home.inert = true;
    }
    cube.classList.add("flying");
    if (cube.parentElement !== root) root.append(cube);
  }
  function move(j: Flight, now: number) {
    const { from: a, dest, started, prep, duration, dir, apex, local } = j;
    const b = box(dest);
    if (!b) {
      land(home, false);
      schedule();
      return;
    }
    const u = clamp((now - started - prep) / duration, 0, 1);
    const settle = now - started - prep - duration;
    if (settle >= 202) {
      land(dest);
      return;
    }
    const tuck = prep ? Math.sin(Math.PI * clamp((now - started) / prep, 0, 1)) : 0;
    const path = 0.78 * u + 0.22 * smooth(u);
    const arch = 4 * u * (1 - u),
      rise = Math.sin(Math.PI * u);
    const impact = settle > 0 ? Math.sin(settle * 0.043) * Math.exp(-settle * 0.017) : 0;
    const landHop = settle > 0 ? Math.max(0, -impact) * 30 : 0;
    const face = u < 0.45 ? a.face : b.face;
    const shift = local ? dir * 8 * rise : 0;
    const x = a.x + (b.x - a.x) * path + shift - dir * tuck * 3;
    // The highest safe quadratic arc has a tangent at the top of
    // the available space. Re-measure the destination during each flight.
    const w = a.w + (b.w - a.w) * u;
    const ceiling = dest.closest(".chapter") ? clamp(sticky.getBoundingClientRect().bottom, 0, 68) : 0;
    const spare = (p: Point) => Math.sqrt(Math.max(0, p.y - 0.86 * p.w - ceiling - 9));
    const height = Math.min(apex, 0.241 * (spare(a) + spare(b)) ** 2);
    const y = a.y + (b.y - a.y) * u - height * arch - landHop;
    const size = w / 140;
    const tilt = (local ? 8 : 17) * dir * Math.sin(2 * Math.PI * u) - dir * 7 * tuck + impact * 8 * dir;
    const squish = 1 + 0.14 * tuck + 0.29 * impact - 0.085 * Math.sin(Math.PI * u * 2);
    const yaw = a.face !== b.face ? 1 - 0.4 * Math.exp(-((u - 0.45) ** 2) / 0.003) : 1;
    j.solo = j.startSolo + ((dest === home ? 0 : 1) - j.startSolo) * smooth(u);
    cube.style.setProperty("--solo", String(j.solo));
    const slope = Math.atan2(b.y - a.y - 4 * height * (1 - 2 * u), b.x - a.x);
    wake.style.opacity = String(local ? 0 : 0.82 * rise);
    wake.style.transform = `translate3d(${x - 96}px,${y - w * 0.43 - 24}px,0) rotate(${slope}rad) translateX(${-w * 0.43}px) scale(${Math.min(1, w / 138)})`;
    j.here = { x, y, w, face };
    cube.style.transform = `translate3d(${x - 70}px,${y - 122.64}px,0) rotate(${tilt}deg) scale(${face * size * squish * yaw},${size / squish})`;
    ink.jump(face, dir * 0.87, u < 0.52 ? -0.85 : 0.95, true);
  }
  function step(now: number) {
    frame = 0;
    if (latest || !trip) {
      latest = false;
      const d = destination();
      if (!enabled() || still()) land(d, false);
      else if (d !== (trip?.dest || dock) || (!trip && slot(d) !== cube.parentElement)) launch(d, now);
      else if (requested === d && !trip && d !== home) launch(d, now, true);
      requested = null;
    }
    if (trip) move(trip, now);
    if (trip && !frame) frame = requestAnimationFrame(step);
    else if (!trip) last = box(dock) || last;
  }
  function schedule() {
    latest = true;
    if (!frame) frame = requestAnimationFrame(step);
  }
  function focus(event: Event) {
    if (!(event.target instanceof Element)) return;
    const block = event.target.closest(".chapter");
    if (block) requested = block.querySelector(".upper");
    else if (event.target.closest("#teams")) requested = root.querySelector(".permissions");
    else if (event.target.closest("details"))
      requested = event.target.closest("details")!.querySelector(".related");
    schedule();
  }
  const controller = new AbortController();
  const signal = controller.signal;
  land(home, false);
  root.addEventListener("click", focus, { signal, capture: true });
  window.addEventListener("scroll", schedule, { signal, passive: true });
  media.addEventListener("change", schedule, { signal });
  window.addEventListener("pageshow", schedule, { signal });
  const positions = new ResizeObserver(schedule);
  positions.observe(root);
  root.querySelectorAll(".chapter,#demo,.intro,#teams,#faq").forEach((el) => positions.observe(el));
  const mode = new MutationObserver(() => {
    ink.pause(paused());
    parcel.pause(paused());
    schedule();
  });
  mode.observe(root, { attributeFilter: ["class"] });
  return () => {
    controller.abort();
    positions.disconnect();
    mode.disconnect();
    cancelAnimationFrame(frame);
    ink.destroy();
    parcel.destroy();
    cube.remove();
    label.remove();
    dock.classList.remove("arrived");
    home.classList.remove("away");
    home.inert = false;
  };
}
