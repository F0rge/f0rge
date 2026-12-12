import { crew, type Character } from "./cast";
import { model } from "./art";
import { createDrawing } from "./original";

type Point = [number, number];
const rad = Math.PI / 180;
const number = (n: number) => Math.round(n * 100) / 100;
const xy = (p: Point) => p.map(number).join(" ");
function link(pts: Point[]) {
  return "M" + pts.map(xy).join("L") + "Z";
}
function rounded(pts: Point[], r = 10) {
  const cut = (a: Point, b: Point) => {
    const d = r / Math.hypot(a[0] - b[0], a[1] - b[1]);
    return xy([a[0] + (b[0] - a[0]) * d, a[1] + (b[1] - a[1]) * d]);
  };
  return (
    pts
      .map(
        (p, i) => (i ? "L" : "M") + cut(p, pts[(i + 5) % 6]) + "Q" + xy(p) + " " + cut(p, pts[(i + 1) % 6]),
      )
      .join("") + "Z"
  );
}
const unit = (n: number) => Math.max(0, Math.min(n, 1));
const ease = (t: number, a: number, b: number) => {
  const n = unit((t - a) / (b - a));
  return n * n * (3 - 2 * n);
};
const beat = (t: number, a: number, b: number, c: number, d: number) => ease(t, a, b) - ease(t, c, d);
const jump = (t: number, start: number, duration: number) => {
  const n = unit((t - start) / duration);
  return 4 * n * (1 - n);
};
let serial = 0;
export type Gaze = { x: number; y: number; weight: number };
export function createBox(host: HTMLElement, key: Character, right = false) {
  const dir = right ? -1 : 1;
  const {
    size: [w, h, d],
    cycle,
  } = crew[key];
  if (key === "nova") {
    const old = createDrawing(host, "night", "loader");
    const svg = host.querySelector("svg")!;
    if (right) svg.style.transform = "scaleX(-1)";
    return {
      draw(time: number, gaze: Gaze = { x: 0, y: 0, weight: 0 }, tap = 0) {
        old.draw(time, { ...gaze, x: gaze.x * dir }, tap);
      },
    };
  }
  host.innerHTML = model(key, "wh" + ++serial + "-", dir);
  const parts: Record<string, SVGElement> = {};
  host.querySelectorAll<SVGElement>("[data-rig]").forEach((node) => (parts[node.dataset.rig!] = node));
  const set = (part: string, value: string | number, prop = "transform") => {
    const el = parts[part],
      v = String(value);
    if (el.getAttribute(prop) !== v) el.setAttribute(prop, v);
  };
  if (key === "hugo")
    parts.skid.innerHTML =
      '<path fill="#d89a5c"/><path fill="#95643f"/><path stroke-width="8" stroke="#533522" fill="none"/>';
  const faceScale = key === "hugo" ? 1.02 : Math.min((h - 9) / 145, (w - 5) / 123);
  const scale = key === "fern" ? 0.95 : 1;
  function draw(time: number, gaze: Gaze = { x: 0, y: 0, weight: 0 }, tap = 0) {
    const progress = (time % cycle) / cycle,
      t = progress * 1000;
    const s = Math.sin(progress * 2 * Math.PI),
      s2 = Math.sin(progress * 4 * Math.PI);
    const a = beat(t, 60, 125, 268, 355),
      b = beat(t, 420, 505, 690, 760);
    let blink = Math.max(beat(t, 345, 363, 370, 392), beat(t, 794, 809, 815, 835));
    let gx = -0.23 - 0.43 * a + 0.97 * b,
      gy = -0.06 - 0.5 * a + 0.28 * b,
      lean = -3 - 4 * a + 4 * b,
      turn = 0,
      pitch = 0;
    let lift = 2.2 + 1.5 * s,
      dx = 0,
      squeeze = 0,
      length = 1,
      brow = -3,
      smile = 0.36 + 0.5 * a,
      shut = 0;
    let crown = 0,
      flourish = 0;
    switch (key) {
      case "hugo": {
        const notice = beat(t, 168, 325, 465, 674),
          drift = beat(t, 570, 733, 809, 940);
        gx = -0.34 - 0.55 * notice + 0.33 * drift;
        gy = 0.18 + 0.8 * notice - 0.4 * drift;
        shut = 0.54 - 0.16 * notice + 0.22 * drift;
        lean = 0.6 - 3 * notice + drift;
        turn = 2 * s + 1;
        pitch = 4 * notice;
        lift = 0;
        blink = beat(t, 630, 698, 733, 808);
        smile = 0.03 + 0.17 * notice;
        brow = 2 - 4 * notice;
        flourish = beat(t, 390, 527, 668, 770);
        shut += 0.35 * flourish;
        squeeze = 0.014 * s + 0.108 * flourish - 0.04 * beat(t, 754, 810, 823, 960);
        length = 1 + 0.07 * flourish;
        lean += 3 * flourish;
        break;
      }
      case "pip": {
        const bark = jump(t, 125, 88) + jump(t, 227, 75) + jump(t, 331, 100) + jump(t, 692, 116);
        const rush = beat(t, 58, 150, 354, 470) - beat(t, 604, 690, 805, 880);
        const tremble = Math.sin(t * 0.16) * (a + b);
        gx = -0.65 + 0.82 * b - 0.3 * bark;
        gy = -0.7 + 0.3 * b - 0.2 * bark;
        dx = -rush * 24 + tremble * 2.7;
        lift = 3 + 43 * bark;
        lean = 6 * s2 - 12 * rush + tremble * 2;
        pitch = -5 * bark;
        blink = beat(t, 496, 516, 527, 548);
        squeeze = 0.08 * beat(t, 63, 106, 116, 146) - 0.05 * bark + 0.02 * tremble;
        smile = 0.35 + 0.95 * bark;
        brow = -12 * a + 9 * b;
        flourish = bark;
        break;
      }
      case "fern": {
        // The tip finds the light before the carton turns. Each leaf catches up in turn.
        const grow = beat(t, 155, 412, 698, 961),
          sun = beat(t, 302, 527, 608, 811);
        const L = 39 + 51 * grow + 3 * s2,
          wave = 6 * s2 - 7 * sun;
        crown = 8 * s - 14 * grow + 6 * sun;
        set("stem", `M0 1 Q${number(9 * s)} ${number(-L * 0.54)} ${number(wave)} ${number(-L)}`, "d");
        for (let i = 0; i < 4; i++) {
          const side = i % 2 ? -1 : 1,
            k = i < 2 ? 0.69 + 0.38 * grow : 0.68 * beat(t, 220 + i * 24, 410 + i * 24, 686, 846);
          const f = [0.22, 0.34, 0.55, 0.64][i];
          set(
            "leaf" + i,
            `translate(${number(18 * s * (1 - f) * f + wave * f * f)} ${number(-L * f)}) scale(${number(side * k)} ${number(k)}) rotate(${number((i < 2 ? -15 : -23) * grow + 6 * Math.sin(progress * 12.566 - i))})`,
          );
        }
        set(
          "bloom",
          `translate(${number(wave)} ${number(-L)}) rotate(${number(18 * s2)}) scale(${number(beat(t, 286, 395, 718, 808))})`,
        );
        for (let i = 0; i < 8; i++) {
          const petal = beat(t, 336 + 12 * i, 412 + 12 * i, 646 + 9 * i, 777 + 6 * i);
          set("petal" + i, `scale(${number(0.26 + 0.74 * petal)} ${number(0.18 + 0.82 * petal)})`);
        }
        gx = -0.08 - 0.72 * grow + 0.51 * sun;
        gy = -0.8 * grow - 0.16;
        lean = 4 * s - 6 * grow;
        turn = 3 * s;
        smile = 0.15 + 1.12 * sun;
        blink = Math.max(
          beat(t, 148, 174, 199, 222),
          beat(t, 478, 530, 616, 674),
          beat(t, 856, 873, 889, 910),
        );
        squeeze = 0.07 * beat(t, 97, 163, 193, 248) - 0.082 * grow;
        flourish = sun;
        break;
      }
      case "volt": {
        const charge = beat(t, 25, 522, 755, 962);
        for (let i = 0; i < 4; i++) set("bar" + i, charge > 0.18 + i * 0.22 ? 1 : 0.1, "opacity");
        flourish = beat(t, 454, 529, 643, 723);
        set("spark", number(flourish), "opacity");
        shut = 0.52 * (1 - charge);
        lean = 5 - 11 * charge;
        lift = 1 + 24 * jump(t, 495, 212);
        dx = flourish * Math.sin(t * 0.28) * 2;
        smile = 0.07 + 0.83 * charge;
        gy = 0.68 - 1.42 * charge;
        break;
      }
      case "patch": {
        const fix = beat(t, 198, 294, 561, 682);
        set(
          "wrench",
          `translate(35 -5) rotate(${number(fix * (27 + 21 * Math.cos(0.055 * t)))}) scale(${number(fix)})`,
        );
        crown = -4 + 8 * s2;
        lean = 3 * s - 8 * a + 4 * b;
        gx = -0.9 * a + 0.66 * b;
        gy = 0.72 * a - 0.84 * b;
        flourish = beat(t, 380, 422, 435, 491) + beat(t, 506, 533, 551, 605);
        lift = 3 + 6 * flourish;
        shut = 0.32 * a;
        smile = 0.2 + 0.68 * b;
        break;
      }
    }
    const attention = gaze.weight * (key === "hugo" ? 0.47 : 1);
    gx += attention * (gaze.x * dir - gx);
    gy += attention * (gaze.y - gy);
    if (key === "hugo") {
      shut = Math.max(0.08, shut - 0.42 * tap);
      brow -= tap * 9;
      smile += tap * 0.2;
    } else {
      blink = Math.max(blink, tap * 0.83);
      smile = unit(smile + tap * 0.52);
      lean += tap * 4;
      lift += tap * 12;
    }
    const yaw = (30 + turn + gx * 5 + (key === "hugo" ? 3 : 1.75 * s)) * rad;
    const elev = (18 + pitch + gy * 5 + 1.3 * s2) * rad;
    const U = Math.cos(yaw),
      V = Math.sin(yaw),
      A = Math.sin(elev),
      B = Math.cos(elev);
    const W = w * length,
      H = h * (1 - squeeze),
      D = d;
    const pt = (x: number, y: number, z: number): Point => [
      (x - W / 2) * U + (z - D / 2) * V,
      (x - W / 2) * V * A + (y - H / 2) * B - (z - D / 2) * U * A,
    ];
    const l = pt(0, 0, 0),
      m = pt(W, 0, 0),
      r = pt(W, 0, D),
      p = pt(0, 0, D),
      f = pt(W, H, 0),
      g = pt(W, H, D),
      q = pt(0, H, 0);
    const contour = rounded([l, p, r, g, f, q], key === "hugo" ? 5 : 11);
    const rotation = lean * rad;
    const foot = key === "hugo" ? 18 : 0;
    const low = Math.max(...[f, q, g].map(([x, y]) => x * Math.sin(rotation) + y * Math.cos(rotation)));
    const cx = 160 + dir * dx,
      cy = 285 - scale * (low + foot) - lift;
    set(
      "actor",
      `translate(${number(cx)} ${number(cy)}) scale(${dir * scale} ${scale}) rotate(${number(lean)})`,
    );
    set("shadow", number(cx), "cx");
    set("shadow", number(0.86 - lift * 0.009), "opacity");
    set("outline", contour, "d");
    set("mask", contour, "d");
    set("bevel", contour, "d");
    set("roof", link([l, p, r, m]), "d");
    set("wall", link([m, r, g, f]), "d");
    set("seams", "M" + xy(l) + "L" + xy(m) + "L" + xy(r) + "M" + xy(m) + "L" + xy(f), "d");
    const matrix = (a: number, b: number, c: number, d: number, origin: Point) =>
      "matrix(" + [a, b, c, d, ...origin].map((n) => n.toFixed(4)).join(" ") + ")";
    set("side", matrix(V, -U * A, 0, B * (1 - squeeze), m));
    set("top", matrix(U * length, V * A * length, V, -U * A, l));
    set("front", matrix(U * length, V * A * length, 0, B * (1 - squeeze), l));
    if (key === "hugo") {
      const paths = parts.skid.children,
        bot = (t: Point): Point => [t[0], t[1] + 18];
      paths[0].setAttribute("d", link([q, f, bot(f), bot(q)]));
      paths[1].setAttribute("d", link([f, g, bot(g), bot(f)]));
      paths[2].setAttribute(
        "d",
        [18, W * 0.54].map((t) => "M" + xy(pt(t, H + 11, 0)) + "L" + xy(pt(t + 65, H + 11, 0))).join("") +
          "M" +
          xy(pt(W, H + 11, 24)) +
          "L" +
          xy(pt(W, H + 11, 105)),
      );
    }
    set(
      "face",
      matrix(U, V * A, 0, B, l) +
        ` translate(${number(W * 0.5)} ${number(H * 0.49)}) scale(${number(faceScale)} ${number(faceScale * (1 - squeeze))})`,
    );
    const eyeOpen = 1 - blink * 0.95;
    set("eye", `translate(${number(3 * gx)} ${number(2 * gy)})`);
    set("socket", `scale(1 ${number(eyeOpen)})`);
    set("inside", number(ease(eyeOpen, 0.07, 0.45)), "opacity");
    set("aperture", number(-38 * eyeOpen), "y");
    set("aperture", number(76 * eyeOpen), "height");
    set("aperture", number(18 * eyeOpen), "ry");
    set(
      "iris",
      `translate(${number(14 * gx)} ${number(8 * gy)}) scale(${number(key === "pip" ? 1.07 : key === "hugo" ? 0.91 : 1)})`,
    );
    set("lid", `M-50 -54H50V${number(-45 + 67 * shut)}l-100 ${number(5 * shut)}Z`, "d");
    set(
      "brow",
      `translate(${number(gx * 6)} ${number(-50 - 3 * a + 6 * blink)}) rotate(${number(brow + gx * 4)})`,
    );
    set(
      "brow",
      key === "hugo"
        ? "M-32 -2L32 -3L30 3L-32 6Z"
        : key === "pip"
          ? "M-31 -6Q-12 2 32 -6Q8 10 -31 1Z"
          : "M-33 2Q-22 -8 -6 -6Q17 -1 32 -6Q22 3 -6 0Q-25 -2 -33 5Z",
      "d",
    );
    set(
      "mouth",
      `translate(${number((key === "pip" && flourish > 0.38 ? 7 : 11) + gx * 4)} 54) rotate(${number(-4 * smile)})`,
    );
    set(
      "mouth",
      key === "pip" && flourish > 0.38
        ? "M-12 -1C-11 -15 12 -15 13 -2C15 14 -14 14 -12 -1Z"
        : `M-16 -2 Q0 ${number(3 * smile)} 16 ${number(-2 - 3 * smile)} Q5 ${number(1 + 19 * smile)} -16 -2Z`,
      "d",
    );
    const line = (d: string) => {
      set("mouth", "none", "fill");
      set("mouth", d, "d");
    };
    if (key === "fern") {
      set("brow", "M-34 2Q-22 -13 11 -3Q20 0 29 -4Q20 4 9 2Q-17 -6 -34 2Z", "d");
      set("mouth", `translate(1 52) scale(${number(0.73 + smile * 0.44)})`);
      line("M-17 -3Q-3 15 14 -4");
    }
    if (key === "hugo") {
      set("mouth", `translate(-4 54) scale(${number(1 + flourish * 0.28)} ${number(0.47 + 1.5 * flourish)})`);
      set("mouth", "M-11 0C-10 -8 12 -9 12 0C12 8 -11 9 -11 0Z", "d");
    }
    if (key === "patch") {
      set("brow", "M-32 -6L-7 -4L2 1L32 -6L31 1L2 6L-7 1L-30 0Z", "d");
      line("M-14 0H7L14 -5");
    }
    set(
      "crest",
      `translate(${xy(pt(W / 2, 0, D / 2))}) rotate(${number(crown)}) skewY(${number(9 + gx * 3)})`,
    );
    const fx = key === "patch" ? 111 : key === "pip" ? -94 : 82;
    set(
      "effect",
      `translate(${number(cx + dir * fx)} ${number(cy - (key === "pip" ? 62 : 80) - flourish * 18)}) scale(${number(dir * flourish)} ${number(flourish)})`,
    );
  }
  return { draw };
}
