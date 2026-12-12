/** Firstout's one-eyed cube. Geometry, drawing and motion are independent of React. */
type Look = "ink" | "night" | "parcel";
export type Scene = "tag" | "receipt" | "loader";
type Options = { look: Look; scene: Scene };
type Point = [number, number];
type Gaze = { x: number; y: number; weight: number };
const black = "#161616";
const blue = "#0f62fe";
const pi = Math.PI;
const radians = pi / 180;
const fixed = (n: number) => +n.toFixed(3);
const clamp = (n: number, min = 0, max = 1) => Math.min(max, Math.max(min, n));
const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const coords = (pt: Point) => pt.map(fixed).join(" ");
function ease(t: number, a: number, b: number) {
  const x = clamp((t - a) / (b - a));
  return x * x * (3 - 2 * x);
}
// The eye moves first. The body catches up, holds the pose, then settles.
function hold(t: number, start: number, arrive: number, leave: number, end: number) {
  return ease(t, start, arrive) - ease(t, leave, end);
}
function roundPolygon(points: Point[], distance: number) {
  const cut = (p: Point, q: Point) => {
    const t = distance / Math.hypot(p[0] - q[0], p[1] - q[1]);
    return coords([mix(p[0], q[0], t), mix(p[1], q[1], t)]);
  };
  return (
    points
      .map((p, i) => {
        const prev = points[(i + points.length - 1) % points.length],
          next = points[(i + 1) % points.length];
        return (i ? "L" : "M") + cut(p, prev) + "Q" + coords(p) + " " + cut(p, next);
      })
      .join("") + "Z"
  );
}

/** Orthographic projection. Each facial feature inherits the front plane's basis. */
function project(yaw: number, pitch: number, corner: number) {
  const u = Math.cos(yaw * radians),
    v = Math.sin(yaw * radians);
  const a = Math.sin(pitch * radians),
    b = Math.cos(pitch * radians);
  const point = (x: number, y: number, z: number): Point => [
    (x - 80) * u + (z - 80) * v,
    (x - 80) * v * a + (y - 80) * b - (z - 80) * u * a,
  ];
  const left = point(0, 0, 0),
    peak = point(0, 0, 160),
    right = point(160, 0, 160);
  const floor = point(160, 160, 0),
    neck = point(160, 0, 0),
    back = point(160, 160, 160);
  const L = coords(left),
    R = coords(right),
    N = coords(neck),
    B = coords(floor);
  return {
    point,
    sideMatrix: "matrix(" + [v, -u * a, 0, b, ...neck].map(fixed).join(" ") + ")",
    shell: roundPolygon([left, peak, right, back, floor, point(0, 160, 0)], corner),
    top: "M" + L + "L" + coords(peak) + "L" + R + "L" + N + "Z",
    side: "M" + N + "L" + R + "L" + coords(back) + "L" + B + "Z",
    edge: "M" + L + "L" + N + "L" + R + "M" + N + "L" + B,
    face: "matrix(" + [u, v * a, 0, b, ...left].map(fixed).join(" ") + ")",
  };
}

function objectArt(scene: Scene, id: string, ink: boolean) {
  if (scene === "loader") return "";
  const outlined = ink ? 3.5 : 2.7;
  const detail =
    scene === "tag"
      ? `
    <path d="M-23 -1 C-47 -40 9 -67 8 -35 C8 -16 -22 -23 -6 0" fill="none" stroke="#161616" stroke-width="3.2" stroke-linecap="round"/>
    <path d="M-14 -7H14L38 19V88Q38 93 33 93H-33Q-38 93 -38 88V19Z" fill="#0043ce" stroke="#161616" stroke-width="${outlined}" transform="translate(-4 2)"/>
    <path d="M-14 -7H14L38 19V88Q38 93 33 93H-33Q-38 93 -38 88V19Z" fill="url(#${id}tag)" stroke="#161616" stroke-width="${outlined}" stroke-linejoin="round"/>
    <circle cy="7" r="6" fill="white" stroke="#161616" stroke-width="2.6"/>
    <path d="M0 6Q-10 -2 -5 -18" stroke="#161616" stroke-width="3" fill="none" stroke-linecap="round"/>
    <path d="M-25 34H25V77H-25Z" fill="white"/>
    <path d="M-19 41V70M-15 41V70M-6 41V70M3 41V70M8 41V70M17 41V70" stroke="#161616" stroke-width="2"/>
    <path d="M-10 41V67M-1 41V67M13 41V67M21 41V67" stroke="#161616" stroke-width="3.5"/>
    <path data-part="scan" d="M-30 42H30" stroke="#82cfff" stroke-width="4" stroke-linecap="round"/>`
      : `
    <path d="M-52 -20Q-41 -27 -36 -11L-28 3H-56Q-62 -14 -52 -20Z" fill="#c6c6c6" stroke="#161616" stroke-width="${outlined}" stroke-linejoin="round"/>
    <path d="M-49 -21H29Q43 -21 44 2L45 64Q45 77 51 84L41 80L33 88L24 81L15 88L6 81L-3 88L-12 81L-21 88L-29 81L-36 86Q-40 74 -40 61L-39 -4Q-39 -18 -49 -21Z" fill="url(#${id}paper)" stroke="#161616" stroke-width="${outlined}" stroke-linejoin="round"/>
    <path d="M-26 -3H2" stroke="#0f62fe" stroke-width="6"/>
    <path d="M-26 13H1M15 13H29M-26 23H-5M15 23H29M-26 33H4M15 33H29" stroke="#393939" stroke-width="3.8"/>
    <path d="M-26 45H30" stroke="#8d8d8d" stroke-width="2" stroke-dasharray="4 3"/>
    <path d="M-26 59H-3" stroke="#161616" stroke-width="5"/>
    <g data-part="stamp"><circle cx="32" cy="69" r="22.5" fill="#0f62fe" stroke="white" stroke-width="3.4"/>
    <path d="M21 68L29 76L44 60" fill="none" stroke="white" stroke-width="4.3" stroke-linejoin="round"/></g>`;
  return `<g data-part="prop">${detail}</g>
    <g data-part="accent" fill="none" stroke="#161616" stroke-width="4.6" stroke-linecap="round">
      <path d="M1 22L-15 15M13 9L0 -9M31 3L28 -14"/>
    </g>`;
}

type SecondSet = "night" | "parcel";

/** The same front and side planes carry all the moving details. */
function additionalArtwork(id: string, scene: Scene, look: SecondSet) {
  const night = look === "night",
    parcel = look === "parcel";
  const border = night ? "#10141e" : parcel ? "#37271e" : "#001141";
  const ref = (key: string) => "url(#" + id + key + ")";
  const mirror = scene === "tag" ? -1 : 1;
  const gradient = (key: string, a: string, b: string) =>
    `<linearGradient id="${id + key}" x1=".1" y1="0" x2=".85" y2="1"><stop stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient>`;
  const tones = night
    ? [
        gradient("front", "#343c4a", "#13171f"),
        gradient("top", "#737c89", "#434a58"),
        gradient("side", "#252934", "#03060c"),
      ]
    : [
        gradient("front", "#ffe6bb", "#f5c485"),
        gradient("top", "#fff0d5", "#f3ce97"),
        gradient("side", "#d99b58", "#b77137"),
      ];
  const side = night
    ? `
    <path d="M12 17H148V143H12Z" stroke="#424955" fill="none" stroke-width="1.6"/>
    <g fill="#4d535e"><rect x="26" y="106" width="12" height="22" rx="4"/><rect x="47" y="92" width="12" height="36" rx="4"/><rect x="68" y="78" width="12" height="50" rx="4"/></g>
    <g fill="#82cfff"><rect data-part="signal0" x="26" y="106" width="12" height="22" rx="4"/><rect data-part="signal1" x="47" y="92" width="12" height="36" rx="4"/><rect data-part="signal2" x="68" y="78" width="12" height="50" rx="4"/></g>
    <path d="M100 32H134M100 43H134M100 54H134" stroke="#080b13" stroke-width="5"/>`
    : `
    <path d="M24 28H77V35H24Z" fill="#af6a31" opacity=".8"/>
    <g stroke="#402c1f" stroke-width="5" stroke-linecap="square" stroke-linejoin="miter" fill="none"><path d="M34 87V59M24 69L34 59L44 69M68 87V59M58 69L68 59L78 69M22 96H80"/></g>
    <path d="M21 112V138M28 112V138M42 112V138M51 112V138M59 112V138M76 112V138M88 112V138M95 112V138M111 112V138M125 112V138" stroke="#392618" stroke-width="3"/><path d="M35 112V138M67 112V138M82 112V138M102 112V138M118 112V138M136 112V138" stroke="#392618" stroke-width="5"/>`;
  const iris = night
    ? `
    <circle r="30" fill="#003a76" stroke="#33b1ff" stroke-width="2.5"/><circle r="25" fill="${ref("aqua")}"/>
    <rect x="-16" y="-16" width="32" height="32" rx="10" fill="#051322"/>
    <rect x="-16" y="-18" width="11" height="11" rx="3" fill="white"/><circle cx="11" cy="8" r="3" fill="#defbff"/>`
    : `<rect x="-29" y="-31" width="58" height="62" rx="23" fill="#503120"/><rect x="-24" y="-28" width="48" height="53" rx="20" fill="#1e1514"/><ellipse cx="-11" cy="-14" rx="8" ry="9" fill="#fff"/><circle cx="10" cy="7" r="4" fill="#fff7e3"/>`;
  const eyeWidth = night ? 100 : parcel ? 83 : 100,
    eyeHeight = night ? 78 : parcel ? 71 : 78;
  const radius = night ? 17 : parcel ? 22 : 14;
  const topArt = parcel
    ? `
    <g stroke="#402c1f" stroke-linejoin="round" stroke-width="2.6">
      <g data-part="leftLid"><path d="M0 0H80V160H0Z" fill="#ffe6ba"/><path d="M58 0H80V160H58Z" stroke="none" fill="#0f62fe"/><path d="M63 0V160" stroke="#78a9ff" stroke-width="2" stroke-dasharray="6 4"/></g>
      <g data-part="rightLid"><path d="M0 0H80V160H0Z" fill="#ffdda5"/><path d="M58 0H80V160H58Z" stroke="none" fill="#0043ce"/><path d="M63 0V160" stroke="#78a9ff" stroke-width="2" stroke-dasharray="6 4"/></g>
    </g>
    <g data-part="confetti"><path d="M-12 -55Q-11 -40 3 -39Q-11 -38 -12 -22Q-13 -38 -27 -39Q-13 -40 -12 -55" fill="#0f62fe" stroke="#161616" stroke-width="1.8"/><path d="M13 -14L23 -28M-37 -11L-44 -20" stroke="#161616" stroke-width="4" stroke-linecap="round"/></g>`
    : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" viewBox="${scene === "loader" ? "10 -2 320 320" : "0 0 340 340"}" style="display:block;width:100%;height:auto;overflow:visible">
   <defs>
    ${tones.join("")}
    ${gradient("aqua", "#defbff", "#1192e8")}${gradient("paper", "#fff", "#edf0f5")}${gradient("tag", "#4589ff", "#0f62fe")}
    ${gradient("sclera", "#d0e2ff", "#fff")}
    <radialGradient id="${id}floor"><stop stop-color="#161616" stop-opacity=".24"/><stop offset="1" stop-color="#161616" stop-opacity="0"/></radialGradient>
    <clipPath id="${id}clip"><path data-part="mask"/></clipPath>
    <clipPath id="${id}eye"><rect data-part="opening" x="${-eyeWidth / 2}" y="${-eyeHeight / 2}" width="${eyeWidth}" height="${eyeHeight}" rx="${radius}"/></clipPath>
   </defs>
   <ellipse data-part="shadow" cy="298" rx="96" ry="15" fill="${ref("floor")}"/>
   <g data-part="body">
     <g clip-path="${ref("clip")}">
      <rect x="-160" y="-160" width="320" height="320" fill="${ref("front")}"/>
      <path data-part="top" fill="${parcel ? "#57361e" : ref("top")}"/>
      <path data-part="side" fill="${ref("side")}"/>
      <g data-part="profile">${side}</g>
      <path data-part="edge" fill="none" stroke="${night ? "#96a4b8" : parcel ? border : "#a6c8ff"}" opacity="${night ? 0.6 : 0.85}" stroke-width="${parcel ? 3 : 2}"/>
     </g>
     <path data-part="outline" stroke="${border}" fill="none" stroke-width="${parcel ? 3.5 : 2.6}" stroke-linejoin="round"/>
     ${topArt}
     <g data-part="face">
       ${parcel ? '<path d="M58 0H102V11L95 8L87 12L80 9L72 12L65 9L58 11Z" fill="#0043ce"/><path d="M18 108L13 116M27 108L22 116M138 108L133 116M147 108L142 116" stroke="#bc6a31" stroke-width="4.2" stroke-linecap="round"/>' : ""}
       <g data-part="socket">
        <g data-part="rim">
         ${night ? `<rect x="-57" y="-46" width="114" height="92" rx="23" fill="#090f1a" stroke="#525c6a" stroke-width="2"/><rect x="-54" y="-43" width="108" height="86" rx="21" fill="#051324" stroke="#0072c3" stroke-width="3.5"/><rect data-part="sweep" x="-54" y="-43" width="108" height="86" rx="21" fill="none" stroke="#82cfff" stroke-width="4" stroke-linecap="round" pathLength="100" stroke-dasharray="32 68"/>` : `<rect x="${-eyeWidth / 2 - 3.5}" y="${-eyeHeight / 2 - 3.5}" width="${eyeWidth + 7}" height="${eyeHeight + 7}" rx="${radius + 3.5}" fill="${border}"/>`}
        </g>
        <g data-part="lens" clip-path="${ref("eye")}">
         <rect x="-60" y="-50" width="120" height="100" fill="${night ? "#051324" : parcel ? "#fffdf9" : ref("sclera")}"/>
         <g data-part="pupil"><g transform="scale(${mirror} 1)">${iris}</g></g>
         ${night ? `<g transform="scale(${mirror} 1)"><path data-part="tick" d="${scene === "loader" ? "M-24 6 Q0 -24 24 6" : "M-25 -1L-7 16L26 -19"}" fill="none" stroke="#82cfff" stroke-width="10" stroke-linecap="round" stroke-linejoin="round" pathLength="1" stroke-dasharray="1"/></g>` : ""}
        </g>
       </g>
       <path data-part="brow" fill="none" stroke="${night ? "#b6efff" : border}" stroke-width="${night ? 6 : 8}" stroke-linecap="round"/>
       <path data-part="smile" fill="${night ? "none" : border}" stroke-linejoin="round" stroke-linecap="round" stroke="${night ? "#82cfff" : border}" stroke-width="${night ? 5 : 3}"/>
     </g>
   </g>
   ${objectArt(scene, id, false)}
  </svg>`;
}

function artwork(id: string, scene: Scene, look: Look) {
  if (look === "night" || look === "parcel") return additionalArtwork(id, scene, look);
  const fill = (n: string) => "url(#" + id + n + ")";
  const blueInk = "#002d9c";
  const mirror = scene === "tag" ? -1 : 1;
  const eye = 86,
    depth = 76,
    radius = 13;
  const panel = (w: number, h: number, r: number, color: string, extra = "") =>
    `<rect x="${-w / 2}" y="${-h / 2}" width="${w}" height="${h}" rx="${r}" fill="${color}" ${extra}/>`;
  const eyeball = `
    <circle r="30" fill="${blue}" stroke="${black}" stroke-width="3"/>

    ${panel(43, 44, 13, "#101116")}
    <circle cx="-11" cy="-14" r="8" fill="#fff"/>
    <circle cx="12" cy="9" r="3.7" fill="#fff" opacity=".95"/>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" viewBox="${scene === "loader" ? "20 22 300 300" : "0 0 340 340"}" style="display:block;width:100%;height:auto;overflow:visible">
  <defs>
    <linearGradient id="${id}tag" x2=".7" y2="1"><stop stop-color="#4589ff"/><stop offset=".9" stop-color="#0f62fe"/></linearGradient>
    <pattern id="${id}dots" width="6" height="6" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1" fill="${blueInk}" opacity=".72"/></pattern>
    <clipPath id="${id}clip"><path data-part="mask"/></clipPath>
    <clipPath id="${id}eye"><rect data-part="opening" x="${-eye / 2}" y="${-depth / 2}" width="${eye}" height="${depth}" rx="${radius}"/></clipPath>
  </defs>
  <ellipse data-part="shadow" cy="298" rx="97" ry="8" fill="#dce4ef"/>
  <g data-part="body">
    <g clip-path="${fill("clip")}">
      <rect x="-150" y="-150" width="300" height="300" fill="white"/>
      <path data-part="top" fill="#d0e2ff"/>
      <path data-part="side" fill="#78a9ff"/>
      ${'<path data-part="dots" fill="' + fill("dots") + '"/>'}
      <path data-part="edge" fill="none" stroke="${black}" stroke-width="3.8" opacity="1"/>
    </g>
    <path data-part="outline" stroke="${black}" fill="none" stroke-linejoin="round" stroke-width="4.5"/>
    <g data-part="face">
      <g data-part="socket">
        <g data-part="rim">

          ${panel(eye + 6, depth + 6, radius + 2, black)}
        </g>
        <g data-part="lens" clip-path="${fill("eye")}">
          ${panel(eye, depth, 0, "#fff")}
          <g data-part="pupil"><g transform="scale(${mirror} 1)">${eyeball}</g></g>
        </g>
      </g>
      <path data-part="brow" fill="${black}" stroke="none" stroke-width="6"/>
      <path data-part="smile" fill="${black}" stroke="${black}" stroke-width="2.5" stroke-linejoin="round" stroke-linecap="round"/>
    </g>
  </g>
  ${'<path data-part="swirl" d="M259 135 C285 97 312 123 295 145 C278 164 280 123 314 100 L330 86 M315 85 L331 85 L330 102" pathLength="1" stroke-dasharray="1" fill="none" stroke="#0f62fe" stroke-width="5.5" stroke-linecap="round" stroke-linejoin="round"/>'}
  ${objectArt(scene, id, true)}
  </svg>`;
}

let sequence = 0;

/** Build a deterministic animation. Times are milliseconds. No clock or listeners here. */
export function createDrawing(host: HTMLElement, look: Look, scene: Scene = "loader") {
  const id = "fo-eye-" + ++sequence + "-";
  const tag = scene === "tag",
    receipt = scene === "receipt",
    single = scene === "loader";
  const dir = tag ? -1 : 1;
  const speed = single ? 3000 : 6000;
  host.innerHTML = artwork(id, scene, look);
  const elements: Record<string, SVGElement> = {};
  host.querySelectorAll<SVGElement>("[data-part]").forEach((el) => {
    elements[el.dataset.part!] = el;
  });
  function set(key: string, value: string, prop = "transform") {
    const node = elements[key];
    if (node.getAttribute(prop) !== value) node.setAttribute(prop, value);
  }
  function drawNew(
    variant: SecondSet,
    t: number,
    s: number,
    wave: number,
    gaze: Gaze,
    tap: number,
    read: number,
    nod: number,
  ) {
    const night = variant === "night",
      parcel = variant === "parcel";
    const snap = hold(t, 95, 250, 560, 780),
      glance = hold(t, 620, 890, 1730, 2020);
    const focus = hold(t, 320, 620, 1110, 1330);
    const success = night ? hold(t, 1380, 1570, 2000, 2210) : 0;
    const surprised = parcel ? hold(t, 630, 1000, 1450, 1900) : 0;
    const tiltBack = hold(t, 380, 690, 710, 1090);
    const rebound = hold(t, 1380, 1530, 1550, 1870);
    const grin = clamp(
      0.24 +
        success * 0.9 +
        surprised * 0.76 +
        rebound * 0.35 +
        hold(t, 1630, 1940, 2250, 2670) * 0.62 +
        tap * 0.62 +
        0.4 * nod,
    );
    // Compress, take off, coast through an arc, then compress on contact.
    const u = clamp((t - 710) / 695);
    const flight = 4 * u * (1 - u);
    const preload = hold(t, 390, 675, 703, 840);
    const impact = hold(t, 1330, 1470, 1490, 1680);
    const extraBounce = hold(t, 1510, 1720, 1740, 2020);
    const blink = Math.max(
      hold(t, night ? 1150 : 520, night ? 1220 : 624, night ? 1250 : 656, night ? 1360 : 772),
      hold(t, night ? 2220 : 2090, night ? 2300 : 2180, night ? 2340 : 2220, night ? 2470 : 2350),
      hold(t, 4560, 4650, 4700, 4830),
      tap * 0.92,
    );
    const gx =
      -0.18 -
      (night ? 0.62 : 0.72) * snap +
      (parcel ? 0.1 : 0.96) * glance -
      0.46 * read +
      0.28 * extraBounce;
    const gy =
      -0.08 +
      (night ? 0.54 : 0.64) * snap -
      (parcel ? 0.87 : 0.42) * glance +
      0.93 * read -
      0.6 * extraBounce;
    const x = mix(gx, dir * gaze.x, gaze.weight),
      y = mix(gy, gaze.y, gaze.weight);
    const angle =
      (single ? -3 : -6) +
      x * 3 +
      2 * s +
      2.6 * read +
      (night ? -7 * focus + 5 * success : 6 * tiltBack - 8 * surprised + 5 * rebound) +
      4 * tap;
    const yaw =
      (night ? 32 : parcel ? 34 : 30) +
      x * 5 +
      2.2 * s -
      (night ? 7 * focus : parcel ? 6 * surprised : 9 * extraBounce);

    const pitch = (parcel ? 23 : 21) + y * 5 + 4 * nod + wave * 1.6 - (parcel ? 6 * surprised : 3 * success);
    const g = project(yaw, pitch, parcel ? 4 : night ? 18 : 13);
    const spring = night ? 0 : parcel ? 0.8 : 1;
    const squash =
      1 + spring * (0.082 * preload + 0.086 * impact - 0.024 * extraBounce) + 0.012 * blink - 0.04 * tap;
    const bob =
      (single ? 2 : 4.7) * wave +
      6 * nod -
      7 * tap +
      (night
        ? 5 * focus - 12 * success
        : (9 * preload + 9 * impact - 6 * extraBounce) * spring - 5 * flight + (parcel ? 10 : 0) * surprised);
    const cx = (single ? 170 : tag ? 144 : 196) + dir * (4 * wave + 4 * x);
    const cy = (single ? 159 : tag ? 153 : 158) + bob;
    const scale = parcel ? 0.95 : 1;
    set("shadow", String(fixed(cx)), "cx");
    set("shadow", String(fixed(92 + 0.97 * bob)), "rx");
    set("shadow", String(fixed(clamp(0.81 + 0.018 * bob))), "opacity");
    set(
      "body",
      `translate(${fixed(cx)} ${fixed(cy)}) scale(${dir} 1) rotate(${fixed(angle)}) scale(${fixed(scale * squash)} ${fixed(scale / squash)})`,
    );
    set("mask", g.shell, "d");
    set("outline", g.shell, "d");
    set("side", g.side, "d");
    set("top", g.top, "d");
    set("edge", g.edge, "d");
    set("face", g.face);
    set("profile", g.sideMatrix);
    if (parcel) {
      // Each flap rotates around its own long edge. The two tape strips travel with the flaps.
      const lid = (right: boolean, amount: number) => {
        const hinge = right ? 160 : 0;
        const theta = amount * radians;
        const p = g.point(hinge, 0, 0),
          q = g.point(hinge + (right ? -1 : 1) * Math.cos(theta), -Math.sin(theta), 0),
          r = g.point(hinge, 0, 1);
        return (
          "matrix(" + [q[0] - p[0], q[1] - p[1], r[0] - p[0], r[1] - p[1], ...p].map(fixed).join(" ") + ")"
        );
      };
      const leftLift = hold(t, 680, 1010, 1100, 1580),
        rightLift = hold(t, 758, 1080, 1210, 1610);
      set("leftLid", lid(false, 50 * leftLift + 12 * extraBounce + 12 * tap * (1 - leftLift) + 6 * nod));
      set("rightLid", lid(true, 58 * rightLift + 8 * extraBounce + 19 * tap * (1 - rightLift) + 9 * nod));
      const magic = hold(t, 875, 1120, 1280, 1480),
        rise = ease(t, 850, 1470);
      const crest = g.point(80, 0, 80);
      set(
        "confetti",
        `translate(${fixed(crest[0] + 12)} ${fixed(crest[1] - 24 - 16 * rise)}) scale(${fixed(magic)})`,
      );
    }
    const depth = night ? 78 : parcel ? 71 : 78;
    const open =
      (1 + (parcel ? 0.054 * surprised : night ? -0.18 * focus : 0.044 * extraBounce) - 0.07 * read) *
        (1 - blink) +
      0.048 * blink;
    set(
      "socket",
      `translate(${fixed(80 + x * (night ? 2 : 4))} ${fixed((parcel ? 81 : 77) + y * 1.6 + 2 * blink)})`,
    );
    set("rim", `scale(1 ${fixed(open)})`);
    set("lens", String(fixed(ease(open, 0.048, 0.3))), "opacity");
    set("opening", String(fixed((-depth * open) / 2)), "y");
    set("opening", String(fixed(depth * open)), "height");
    set("opening", String(fixed((night ? 17 : parcel ? 22 : 14) * open)), "ry");
    set(
      "pupil",
      `translate(${fixed(x * (parcel ? 11 : 15))} ${fixed(y * (parcel ? 8 : 9))}) scale(${fixed((1 - success) * (1 - 0.05 * focus + 0.035 * surprised + 0.02 * extraBounce))})`,
    );
    if (night) {
      set("tick", String(fixed(1 - success)), "stroke-dashoffset");
      set("tick", String(fixed(success)), "opacity");
      set("sweep", String(fixed(-t / 15)), "stroke-dashoffset");
      for (let i = 0; i < 3; i++)
        set(
          "signal" + i,
          String(fixed(0.12 + 0.88 * hold(t, 110 + i * 355, 295 + i * 355, 2020 + i * 90, 2170 + i * 90))),
          "opacity",
        );
    }
    const browTilt = 6 * x + (night ? 9 * focus : parcel ? -7 * surprised : -10 * extraBounce);
    const browY =
      (parcel ? 27 : night ? 20 : 19) +
      7 * blink -
      4 * success -
      3 * surprised -
      (parcel ? 1 : 4) * extraBounce +
      1.6 * read;
    set("brow", `translate(${fixed(81 + 7 * x)} ${fixed(browY)}) rotate(${fixed(browTilt)})`);
    set(
      "brow",
      night ? "M-28 2Q-8 -5 26 -2" : parcel ? "M-22 0Q-6 -7 20 -2" : "M-29 0Q-16 -5 4 -1T27 -3",
      "d",
    );
    set(
      "smile",
      `translate(${fixed((night ? 89 : parcel ? 84 : 96) + x * 4)} ${parcel ? 138 : night ? 136 : 137}) rotate(${fixed(-4 - 7 * grin)}) scale(${fixed(0.86 + 0.24 * grin)} 1)`,
    );
    set(
      "smile",
      night
        ? `M-15 0 Q1 ${fixed(10 + 11 * grin)} 17 -4`
        : `M-19 -3Q2 3 19 -6Q6 ${fixed(12 + 14 * grin)} -19 -3Z`,
      "d",
    );
    return bob;
  }

  // These values come from the page choreography. The same projection and
  // eye rig are used in flight, at a landing and in the original illustration.
  let voice = 0;
  function draw(ms: number, gaze: Gaze = { x: 0, y: 0, weight: 0 }, tap = 0) {
    // At rest he looks towards the centre of the composition.
    const t = (ms + (receipt ? 3950 : 0)) % speed;
    const s = Math.sin((t * 2 * pi) / speed),
      wave = Math.sin((t * 4 * pi) / speed);
    const notice = hold(t, 70, 200, 415, 525);
    const away = hold(t, 415, 525, 690, 930);
    const lookBack = hold(t, 690, 930, 2050, 2460);
    const arch = hold(t, 910, 1190, 1360, 1530);
    const lean = hold(t, 810, 1180, 2070, 2450);
    const turn = hold(t, 490, 690, 835, 1040);
    const peek = hold(t, 1550, 1750, 1910, 2170);
    const read = hold(t, 3050, 3380, 4180, 4650);
    const nod = hold(t, 3520, 3680, 3720, 4010);
    const liftBrow = hold(t, 4620, 4880, 5190, 5650);
    const close = Math.max(
      hold(t, 1380, 1490, 1540, 1700),
      hold(t, 1910, 2010, 2045, 2180) * 0.46,
      hold(t, 4380, 4470, 4510, 4640),
      tap * 0.92,
    );
    if (look === "night" || look === "parcel") {
      const bob = drawNew(look, t, s, wave, gaze, tap, read, nod);
      if (!single) drawObjects(t, s, wave, read, nod, tap, bob, notice, lean, close, liftBrow);
      return;
    }
    const hop = hold(t, 1600, 1900, 1925, 2240) * 12;
    set("swirl", String(fixed(hold(t, 900, 930, 2350, 2460))), "opacity");
    set("swirl", String(fixed(1 - hold(t, 900, 1750, 2020, 2460))), "stroke-dashoffset");
    const autoX = -0.12 - 0.69 * notice + 0.96 * away - 0.83 * lookBack - 0.38 * read + 0.31 * liftBrow;
    const autoY = -0.1 - 0.48 * notice + 0.35 * away - 0.52 * lookBack + 0.98 * read - 0.41 * liftBrow;
    const x = mix(autoX, dir * gaze.x, gaze.weight),
      y = mix(autoY, gaze.y, gaze.weight);
    const yaw = 33 + x * 5 + turn * 4 - lean * 2.7 + 2.6 * s - 2.6 * tap;
    const pitch = 21 + y * 6 + nod * 5 - 2.8 * peek + wave * 1.1;
    const g = project(yaw, pitch, 8);
    const bob = (single ? 2 : 5.1) * wave - 4 * lean + 6 * nod - 4 * peek + 2.5 * close - hop - 11 * tap;
    const tilt =
      (single ? -3 : tag ? -6 : -7) + 2.4 * turn - 5.7 * lean + 1.6 * s + 2.7 * x + 1.9 * read + 4 * tap;
    const squash = 1 + close * 0.028 - peek * 0.018 + nod * 0.027 - tap * 0.05;
    const cx = (single ? 170 : tag ? 144 : 196) + dir * (5 * wave + 4 * x),
      cy = (single ? 157 : tag ? 153 : 158) + bob;
    set("shadow", String(fixed(cx)), "cx");
    set("shadow", String(fixed(63 + bob * 0.55)), "rx");
    set("shadow", String(fixed(clamp(0.83 + bob * 0.014))), "opacity");
    set(
      "body",
      `translate(${fixed(cx)} ${fixed(cy)}) scale(${dir} 1) rotate(${fixed(tilt)}) scale(${fixed(squash)} ${fixed(1 / squash)})`,
    );
    set("mask", g.shell, "d");
    set("outline", g.shell, "d");
    set("top", g.top, "d");
    set("side", g.side, "d");
    set("edge", g.edge, "d");
    set("dots", g.side, "d");
    set("face", g.face);
    const aperture = 1 + 0.11 * lean + 0.06 * notice + 0.09 * peek - 0.06 * arch - 0.04 * read;
    const open = aperture * (1 - close) + 0.045 * close;
    const depth = 76;
    set("socket", `translate(${fixed(80 + x * 4)} ${fixed(77 + y * 2 + 3 * close)})`);
    set("rim", `scale(1 ${fixed(open)})`);
    set("lens", String(fixed(ease(open, 0.045, 0.36))), "opacity");
    set("opening", String(fixed(((depth * open) / 2) * -1)), "y");
    set("opening", String(fixed(depth * open)), "height");
    set("opening", String(fixed(13 * open)), "ry");
    set(
      "pupil",
      `translate(${fixed(x * 14)} ${fixed(y * 12)}) scale(${fixed(1 + 0.075 * peek - 0.04 * read + 0.05 * liftBrow)})`,
    );
    const eyebrowY = 24.5 + close * 9 - arch * 5 - liftBrow * 4 + 2 * read + 1.3 * y;
    const browTilt = -6 * arch + 6 * read + 6 * x + 8 * tap;
    set("brow", `translate(${fixed(79 + x * 7)} ${fixed(eyebrowY)}) rotate(${fixed(browTilt)})`);
    set("brow", "M-39 6 Q-25 -14 -5 -11 C9 -10 23 0 39 -5 C27 9 10 -1 -4 -1 Q-23 -3 -39 8Z", "d");
    const grin = clamp(0.26 + 0.52 * lean + 0.66 * liftBrow + 0.15 * read + 0.65 * tap);
    set(
      "smile",
      `translate(${fixed(96 + x * 3)} 134) rotate(${fixed(-4 - 6 * grin)}) scale(${fixed(0.94 + grin * 0.16)} 1)`,
    );
    const depthSmile = fixed(8 + grin * 14);
    set("smile", `M-16 -1Q2 6 17 -6Q6 ${depthSmile} -16 -1Z`, "d");
    if (tag && voice > 0) {
      const w = fixed(16 - voice * 5);
      set(
        "smile",
        `M-${w} -1 Q0 ${fixed(7 - voice * 14)} ${w} -5 Q4 ${fixed(18 + voice * 10)} -${w} -1Z`,
        "d",
      );
    }
    if (!single) drawObjects(t, s, wave, read, nod, tap, bob, notice, lean, close, liftBrow);
  }
  function drawObjects(
    t: number,
    s: number,
    wave: number,
    read: number,
    nod: number,
    tap: number,
    bob: number,
    notice: number,
    lean: number,
    close: number,
    liftBrow: number,
  ) {
    const propX = (tag ? 267 : 62) + dir * (s * 4 + read * 5);
    const propY = (tag ? 208 : 228) + 5 * s - 12 * read + 5 * nod + tap * 4;
    const marks = 0.82 + 0.18 * notice + 0.24 * lean - 0.33 * close + 0.18 * liftBrow;
    set(
      "accent",
      `translate(${tag ? 27 : 311} ${fixed((tag ? 45 : 44) + bob * 0.6)}) scale(${fixed(-dir * marks)} ${fixed(marks)})`,
    );
    if (tag && !host.closest("#tag")) return;
    set(
      "prop",
      `translate(${fixed(propX)} ${fixed(propY)}) rotate(${fixed((tag ? 16 : -14) + s * 6 + wave * 4 + dir * read * 8)}) scale(0.92)`,
    );
    if (tag) {
      set("scan", `translate(0 ${fixed(29 * ease(t, 3190, 4120))})`);
      set("scan", String(fixed(hold(t, 3140, 3460, 3980, 4200))), "opacity");
    } else {
      const centre = 1 - 0.9 * hold(t, 2990, 3430, 3590, 3800) + 0.16 * hold(t, 3620, 3790, 3810, 4070);
      set("stamp", `translate(32 69) scale(${fixed(centre)}) translate(-32 -69)`);
    }
  }
  draw(0);
  return {
    draw,
    duration: speed,
    expression(talk: number) {
      voice = talk;
    },
  };
}

/** Animate while visible. Call destroy when the host unmounts. */
export function mountCharacter(host: HTMLElement, { look, scene }: Options) {
  const drawing = createDrawing(host, look, scene);
  const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let paused = false,
    visible = true,
    frame = 0,
    elapsed = 0,
    last = 0;
  let face = 1,
    flight = false,
    talkStart = -Infinity;
  let cursorTime = -Infinity,
    clicked = -Infinity;
  const target = { x: 0, y: 0 },
    gaze = { x: 0, y: 0, weight: 0 };
  const paint = (now: number) => {
    const dt = last ? Math.min(now - last, 80) : 0;
    last = now;
    elapsed += dt;
    const k = 1 - Math.exp(-dt / 90);
    gaze.x = mix(gaze.x, target.x, k);
    gaze.y = mix(gaze.y, target.y, k);
    gaze.weight = mix(gaze.weight, 1 - ease(now - cursorTime, 800, 1580), k);
    const since = now - talkStart;
    const voice =
      since < 1760 && since >= 0
        ? hold(since, 0, 90, 1530, 1760) *
          (0.5 + 0.33 * Math.sin(since * 0.034) + 0.17 * Math.sin(since * 0.052))
        : 0;
    drawing.expression(voice);
    drawing.draw(elapsed, gaze, hold(now - clicked, 0, 110, 125, 420));
    frame = requestAnimationFrame(paint);
  };
  const sync = () => {
    cancelAnimationFrame(frame);
    frame = 0;
    last = 0;
    if (motion.matches) {
      drawing.draw(0);
      return;
    }
    if (!paused && visible && !document.hidden) frame = requestAnimationFrame(paint);
  };
  const pointer = (e: PointerEvent) => {
    if (!visible || paused || motion.matches || flight || e.pointerType === "touch") return;
    const r = host.getBoundingClientRect();
    target.x = face * clamp((e.clientX - r.left - r.width / 2) / Math.max(r.width * 0.75, 140), -1, 1);
    target.y = clamp((e.clientY - r.top - r.height * 0.49) / Math.max(r.height * 0.7, 120), -1, 1);
    cursorTime = performance.now();
  };
  const onTap = () => {
    clicked = performance.now();
  };
  const observer = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    sync();
  });
  observer.observe(host);
  motion.addEventListener("change", sync);
  document.addEventListener("visibilitychange", sync);
  window.addEventListener("pointermove", pointer, { passive: true });
  host.addEventListener("pointerdown", onTap);
  sync();
  return {
    jump(direction: number, dx: number, dy: number, inAir: boolean) {
      face = direction;
      flight = inAir;
      if (inAir) {
        target.x = dx * face;
        target.y = dy;
        cursorTime = performance.now();
        talkStart = -Infinity;
      }
    },
    speak() {
      if (paused || motion.matches) return;
      talkStart = cursorTime = performance.now();
      target.x = 0.92;
      target.y = -0.16;
    },
    pause(value: boolean) {
      paused = value;
      sync();
    },
    destroy() {
      cancelAnimationFrame(frame);
      observer.disconnect();
      motion.removeEventListener("change", sync);
      document.removeEventListener("visibilitychange", sync);
      window.removeEventListener("pointermove", pointer);
      host.removeEventListener("pointerdown", onTap);
      host.replaceChildren();
    },
  };
}
