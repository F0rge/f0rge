import { createBox, type Gaze } from "./rig";
import { crew, type Character } from "./cast";

export type ActorOptions = {
  right?: boolean;
  paused?: boolean;
  delay?: number;
  interactive?: boolean;
  reaction?: boolean;
};
/** A single animation clock for the whole cast. Off-screen actors sleep. */
type Actor = {
  visible: boolean;
  paused: boolean;
  time: number;
  cue: number;
  gaze: Gaze;
  interactive: boolean;
  key: Character;
  box: ReturnType<typeof createBox>;
};
const live = new Map<HTMLElement, Actor>();
let frame = 0,
  previous = 0,
  observer: IntersectionObserver,
  media: MediaQueryList;
let target = { x: 0, y: 0, stamp: -1e4 },
  lastPointer = -1e4;
const ease = (n: number) => Math.max(0, Math.min(1, n));
let tracking = false;
function move(ev: PointerEvent) {
  if (ev.pointerType !== "touch") {
    target = { x: ev.clientX, y: ev.clientY, stamp: performance.now() };
    tracking = true;
  }
}
function tick(now: number) {
  frame = 0;
  if (now - previous < 31) {
    frame = requestAnimationFrame(tick);
    return;
  }
  const dt = previous ? Math.min(now - previous, 80) : 0;
  previous = now;
  const active = [...live.entries()].filter(([, v]) => v.visible && !v.paused);
  const fresh = lastPointer !== target.stamp;
  // Read all positions before mutating any SVG attribute.
  if (fresh && tracking)
    for (const [el, item] of active) {
      if (!item.interactive) continue;
      const r = el.getBoundingClientRect();
      const x = (target.x - r.left - r.width / 2) / Math.max(125, r.width),
        y = (target.y - r.top - r.height * 0.55) / Math.max(125, r.height);
      const length = Math.max(1, Math.hypot(x, y));
      item.gaze.x = x / length;
      item.gaze.y = y / length;
    }
  lastPointer = target.stamp;
  for (const [, item] of active) {
    item.time += dt;
    const { gaze, key } = item;
    const attention =
      item.interactive && now - item.cue > 1000 ? ease(1 - (now - target.stamp - 460) / 680) : 0;
    gaze.weight += (attention - gaze.weight) * (1 - Math.exp(-dt / (key === "hugo" ? 530 : 95)));
    const since = now - item.cue;
    item.box.draw(item.time, gaze, Math.sin(Math.PI * ease(since / 310)) * 0.66);
  }
  if (active.length) frame = requestAnimationFrame(tick);
}
function resume() {
  cancelAnimationFrame(frame);
  frame = 0;
  previous = 0;
  if (media.matches) {
    for (const item of live.values()) item.box.draw(0);
    return;
  }
  if (!document.hidden && [...live.values()].some((item) => item.visible && !item.paused))
    frame = requestAnimationFrame(tick);
}
function init() {
  media = window.matchMedia("(prefers-reduced-motion: reduce)");
  media.addEventListener("change", resume);
  document.addEventListener("visibilitychange", resume);
  window.addEventListener("pointermove", move, { passive: true });
  observer = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        const item = live.get(e.target as HTMLElement);
        if (item) item.visible = e.isIntersecting;
      }
      resume();
    },
    { rootMargin: "50px" },
  );
}
export function attach(host: HTMLElement, key: Character, options: ActorOptions = {}) {
  if (!live.size) init();
  const item: Actor = {
    key,
    box: createBox(host, key, !!options.right),
    visible: false,
    paused: !!options.paused,
    time: options.delay ?? 0,
    cue: -1e4,
    gaze: { x: 0, y: 0, weight: 0 },
    interactive: options.interactive ?? true,
  };
  live.set(host, item);
  observer.observe(host);
  item.box.draw(media.matches ? 0 : item.time);
  function act() {
    if (item.paused || media.matches) return;
    const cues: Partial<Record<Character, number>> = {
      hugo: 0.155,
      nova: 0.3,
      volt: 0.38,
      patch: 0.17,
      fern: 0.156,
    };
    item.time = crew[key].cycle * (cues[key] ?? 0.055);
    item.gaze.weight = 0;
    item.cue = performance.now();
  }
  if (options.reaction) host.addEventListener("pointerdown", act);
  return {
    act,
    pause(v: boolean) {
      item.paused = v;
      resume();
    },
    destroy() {
      observer.unobserve(host);
      live.delete(host);
      host.removeEventListener("pointerdown", act);
      host.replaceChildren();
      if (!live.size) {
        observer.disconnect();
        window.removeEventListener("pointermove", move);
        document.removeEventListener("visibilitychange", resume);
        media.removeEventListener("change", resume);
        cancelAnimationFrame(frame);
        frame = 0;
        previous = 0;
      }
    },
  };
}
