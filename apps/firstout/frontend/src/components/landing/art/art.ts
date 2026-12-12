import { crew, type Character } from "./cast";
const ink = "#151b29";
const bars = (x: number, y: number, w: number, h: number) =>
  `<g transform="translate(${x} ${y}) scale(${w / 66} ${h / 22})"><rect width="66" height="22" rx="1" fill="#fffffb"/><path stroke="${ink}" stroke-width="2" d="M5 4v14m4-14v14m7-14v14m4-14v14m10-14v14m4-14v14m7-14v14m8-14v14m4-14v14m8-14v14"/><path stroke="${ink}" stroke-width="4" d="M13 4v14m12-14v14m12-14v14m8-14v14m12-14v14"/></g>`;
const star = (x: number, y: number, s: number, color: string) =>
  `<path fill="${color}" stroke="${ink}" stroke-width="2.5" transform="translate(${x} ${y}) scale(${s})" d="M0 -19 Q1 -2 17 0 Q1 2 0 19 Q-1 2 -17 0 Q-1 -2 0 -19Z"/>`;
const cross = '<path d="M-6 -19H6V-6H19V6H6V19H-6V6H-19V-6H-6Z" fill="white"/>';
const dots = (w: number, h: number) =>
  `<g fill="#152436" opacity=".23">${[10, w - 10].map((x) => [11, h - 11].map((y) => `<circle cx="${x}" cy="${y}" r="2.8"/>`).join("")).join("")}</g>`;
const hazard = (w: number) =>
  `<path d="M0 0H${w}V12H0Z" fill="#ffc638"/><path fill="#1e2630" d="${Array.from({ length: Math.floor(w / 22) }, (_, i) => "M" + (22 * i + 1) + " 0h10l9 12h-10z").join("")}"/>`;
const up =
  '<path fill="none" stroke="currentColor" stroke-width="5.5" d="M-13 12V-14L-22 -5M-13 -14L-4 -5M13 12V-14L4 -5M13 -14L22 -5M-23 20H23"/>';
type Art = {
  front: string;
  side: string;
  lid: string;
  crown: string;
  effect: string;
};
/** Stickers are drawn in the box's own coordinates, so a turn preserves their perspective. */
function details(key: Character, w: number, h: number, d: number, mirror: number): Art {
  const a: Art = { front: "", side: "", lid: "", crown: "", effect: "" };
  const centred = (art: string, x = d / 2, y = h * 0.44) =>
    `<g transform="translate(${x} ${y}) scale(${mirror} 1)">${art}</g>`;
  const strip = (x: number, width: number, color: string, length: number) =>
    `<rect x="${x}" y="0" width="${width}" height="${length}" fill="${color}"/><path d="M${x + 3} 0v${length}" opacity=".28" stroke="white" stroke-width="2"/>`;
  const tape = (c: string, width: number, tail: number) => {
    a.lid += strip((w - width) / 2, width, c, d);
    a.front += `<rect x="${(w - width) / 2}" width="${width}" height="${tail}" fill="${c}"/>`;
  };
  const badge = (mark: string, color: string) =>
    centred(
      `<rect x="-32" y="-32" width="64" height="64" rx="5" fill="#fffcf3"/><g color="${color}">${mark}</g>`,
    );
  switch (key) {
    case "pip":
      tape("#ffe5b6", 32, 13);
      a.lid += '<path d="M71 0V114" stroke="#a74917" stroke-width="2"/>';
      a.front =
        '<path d="M15 88l-4 9m14-9-4 9M123 88l-4 9m14-9-4 9" stroke="#a22214" stroke-width="4" stroke-linecap="round"/>' +
        a.front;
      a.side =
        centred(
          '<g transform="rotate(-8)"><rect x="-45" y="-31" width="90" height="62" rx="6" fill="#fff9df" stroke="#281e1a" stroke-width="3"/><path fill="#f04219" d="M-29 18L-16 0L-29 -18H-11L3 0L-11 18ZM-1 18L12 0L-1 -18H17L31 0L17 18Z"/></g>',
        ) + bars(28, 92, 61, 19);
      a.effect =
        '<path d="M0 0L-19 -13M9 -11L-3 -35M-9 13L-33 10" stroke="#23202c" stroke-width="5" stroke-linecap="round" fill="none"/>';
      break;
    case "hugo":
      for (const x of [18, w - 36]) {
        a.lid += strip(x, 18, "#ffc33a", d);
        a.front +=
          strip(x, 18, "#de9320", h) +
          strip(x + 2, 14, "#ffca44", h) +
          `<rect x="${x - 4}" y="104" rx="3" width="26" height="21" stroke="#1b2b40" stroke-width="3" fill="#c8d3df"/><path stroke="#374b62" stroke-width="5" d="M${x + 1} 114h16"/>`;
      }
      a.front += dots(w, h);
      a.side =
        centred(
          '<rect x="-47" y="-45" width="94" height="90" rx="4" fill="#ffd45c"/><path d="M-30 6L-23 -20H23L30 6Z" fill="#172333"/><circle cy="-20" r="10" stroke="#172333" stroke-width="5" fill="none"/><text text-anchor="middle" fill="#172333" font-size="21" font-family="Arial,sans-serif" font-weight="900" y="31">HEAVY</text>',
        ) +
        dots(d, h) +
        `<g transform="translate(0 121)">${hazard(d)}</g>`;
      a.lid += '<path stroke="#63788f" stroke-width="3" d="M98 0V129"/>';
      break;
    case "fern":
      a.side = badge(up, "#135e46") + bars(29, 102, 64, 20);
      a.front =
        '<path d="M10 28h20M10 38h20M112 28h20M112 38h20" stroke="#116048" stroke-width="4" stroke-linecap="round"/><g fill="#188459"><circle cx="23" cy="93" r="3"/><circle cx="16" cy="86" r="2"/><circle cx="31" cy="85" r="2.5"/></g>';
      a.lid = '<rect x="36" y="38" width="70" height="43" rx="20" fill="#13533e"/>';
      a.crown = `<path data-rig="stem" stroke="#104e34" stroke-linecap="round" stroke-width="6" fill="none"/>
      ${[0, 1, 2, 3].map((i) => `<g data-rig="leaf${i}"><path d="M0 0C-6 -25 -26 -45 -53 -34C-49 -7 -28 6 0 0Z" fill="${["#55bd70", "#a3e363", "#8bec62", "#5bbc43"][i]}" stroke="#124535" stroke-width="3"/><path d="M0 0Q-16 -14 -37 -24M-16 -13L-18 -24" stroke="#176239" stroke-width="2.8" fill="none" stroke-linecap="round"/></g>`).join("")}
      <g data-rig="bloom">${[0, 1, 2, 3, 4, 5, 6, 7].map((i) => `<g transform="rotate(${45 * i})"><path data-rig="petal${i}" d="M0 0C-24 -20 1 -42 10 -24Q17 -10 0 0Z" fill="${i % 2 ? "#fffad9" : "white"}" stroke="#38311c" stroke-width="2"/></g>`).join("")}<circle r="12" fill="#ffb823" stroke="#60381a" stroke-width="2.5"/><path d="M-6 -3Q0 -10 5 -5" fill="none" stroke="#ffe389" stroke-width="4" stroke-linecap="round"/></g>`;
      a.effect = star(0, 0, 0.7, "#ffcb42") + star(19, -22, 0.44, "#ffc93b");
      break;
    case "volt":
      a.front = '<path fill="#343a43" d="M0 0H124V15H0ZM0 151H124V164H0Z"/>';
      a.side =
        centred(
          '<rect x="-36" y="-42" width="72" height="84" fill="#fff59b" stroke="#161616" stroke-width="4" rx="6"/><path d="M3 -33L-21 7H-3L-9 35L22 -9H5L17 -33Z" fill="#201e10"/>',
        ) +
        `<rect x="18" y="127" width="67" height="18" rx="3" fill="#222"/>${[0, 1, 2, 3].map((v) => `<rect data-rig="bar${v}" x="${22 + 16 * v}" y="130" width="12" height="12" fill="#f8ee35"/>`).join("")}`;
      a.lid =
        '<rect x="14" y="20" width="96" height="66" rx="8" fill="#343a43"/><path d="M27 52H51M39 40V64M73 52H97" stroke="#fffde1" stroke-width="6"/>';
      a.effect =
        '<path d="M4 -45L-16 -14H-2L-10 12L17 -22H3L15 -45Z" fill="#ffd12e" stroke="#251e0b" stroke-width="3"/>';
      break;
    case "patch":
      a.front =
        dots(w, h) +
        [12, 132]
          .map(
            (x) =>
              `<rect x="${x}" y="4" width="26" height="24" rx="3" fill="#d4e4ee" stroke="#0a3340" stroke-width="3"/><path d="M${x + 4} 16h18" stroke="#183640" stroke-width="4"/>`,
          )
          .join("");
      a.side =
        centred(
          '<rect x="-33" y="-33" width="66" height="66" fill="#ed5349" rx="10" stroke="#fff" stroke-width="3"/>' +
            cross,
        ) + bars(21, 99, 62, 18);
      a.crown =
        '<path d="M-37 0V-27Q-37 -36 -26 -36H26Q37 -36 37 -27V0" fill="none" stroke="#1b2b39" stroke-width="11"/><path d="M-20 -39H18" stroke="#7894a4" stroke-width="3"/>';
      a.lid = '<rect x="34" y="24" rx="7" width="102" height="50" fill="#247770"/>';
      a.crown +=
        '<g data-rig="wrench"><path d="M-6 0V-45Q-28 -60 -10 -77V-59H8V-77Q28 -61 6 -45V0Z" fill="#deedff" stroke="#142842" stroke-width="4" stroke-linejoin="round"/><circle r="10" stroke="#182333" stroke-width="4" fill="#8caad0"/><path d="M-5 0H5" stroke="#182333" stroke-width="3"/></g>';
      a.effect = star(0, 0, 0.84, "#fdc229");
      break;
  }
  if (key === "hugo")
    a.effect =
      '<path d="M0 -8H20L0 12H20M24 -40H53L24 -10H53" stroke="#456183" stroke-width="6" stroke-linecap="round" stroke-linejoin="round" fill="none"/>';
  return a;
}
export function model(key: Character, id: string, dir: number) {
  const {
    size: [w, h, d],
    palette: [front, top, side, shade],
  } = crew[key];
  const a = details(key, w, h, d, dir);
  const graduate = (name: string, first: string, last: string, opacity = 1) =>
    `<linearGradient id="${id + name}" x1=".15" y1="0" x2=".78" y2="1"><stop stop-color="${first}"/><stop offset="1" stop-color="${last}" stop-opacity="${opacity}"/></linearGradient>`;
  const hue =
    (
      {
        hugo: "#8fdbff",
        pip: "#8c381e",
        fern: "#1b8863",
      } as Record<string, string>
    )[key] ?? "#025ed2";
  return `<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" viewBox="0 0 320 320" style="width:100%;height:auto;display:block;overflow:visible">
 <defs>
 ${graduate("top", top, front)}${graduate("edge", front, side)}${graduate("side", side, shade)}
 <linearGradient id="${id}front" x1=".2" y1=".1" x2=".68" y2="1"><stop stop-color="${top}"/><stop offset=".35" stop-color="${front}"/><stop offset="1" stop-color="${front}"/></linearGradient>
 ${graduate("eye", "#c6d3e2", "white")}
 <linearGradient id="${id}iris" x2=".2" y2="1"><stop stop-color="#122038"/><stop offset="1" stop-color="${hue}"/></linearGradient>
 <radialGradient id="${id}shade"><stop stop-color="#091021" stop-opacity=".35"/><stop offset="1" stop-color="#1f2c40" stop-opacity="0"/></radialGradient>
 <clipPath id="${id}body"><path data-rig="mask"/></clipPath>
 <clipPath id="${id}ap"><rect data-rig="aperture" x="-43" y="-38" width="86" height="76" rx="18"/></clipPath>
 </defs>
 <ellipse data-rig="shadow" cy="285" rx="${0.56 * w + 25}" ry="12" fill="url(#${id}shade)"/>
 <g data-rig="actor">
  <g data-rig="skid" stroke="#262435" stroke-width="3" stroke-linejoin="round"></g>
  <g clip-path="url(#${id}body)">
   <rect x="-200" y="-200" width="400" height="400" fill="url(#${id}front)"/>
   <path data-rig="roof" fill="url(#${id}top)"/><path data-rig="wall" fill="url(#${id}side)"/>
   <g data-rig="top">${a.lid}</g>
   <g data-rig="side">${a.side}</g>
   <g data-rig="front">${a.front}</g>
   <path data-rig="seams" fill="none" stroke="#fff" stroke-width="2.3" opacity=".57"/>
   <path data-rig="bevel" stroke="white" opacity=".16" stroke-width="8" fill="none"/>
  </g>
  <path data-rig="outline" stroke="${ink}" stroke-width="3.1" fill="none" stroke-linejoin="round"/>
  <g data-rig="face">
   <path data-rig="brow" fill="${ink}" stroke="${ink}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>
   <g data-rig="eye">
    <g data-rig="socket">
     <rect x="-47" y="-40" width="94" height="84" rx="21" fill="white" opacity=".6"/>
     <rect x="-46" y="-41" width="92" height="82" rx="20" fill="${ink}"/>
    </g>
    <g data-rig="inside" clip-path="url(#${id}ap)">
     <rect x="-48" y="-50" width="96" height="100" fill="url(#${id}eye)"/>
     <g data-rig="iris">
      <g transform="scale(${dir} 1)">
      <rect x="-30" y="-32" width="60" height="64" rx="25" fill="url(#${id}iris)" stroke="#0c1421" stroke-width="1.8"/>
      <rect x="-22" y="-25" width="44" height="47" rx="19" fill="#101321"/>
      <circle cx="-11" cy="-15" r="8" fill="#fff"/><circle cx="11" cy="6" r="3.5" fill="#fff"/>
      ${key === "volt" ? '<path data-rig="spark" fill="#ffea44" stroke="#fff9ba" stroke-width="1.8" d="M2 -21L-13 3H-2L-6 20L14 -4H4L12 -21Z"/>' : ""}
      </g>
     </g>
     <path data-rig="lid" fill="${front}" stroke="${ink}" stroke-width="3.2"/>
    </g>
   </g>
   <path data-rig="mouth" stroke="${ink}" fill="${ink}" stroke-linecap="round" stroke-linejoin="round" stroke-width="3.8"/>
  </g>
  <g data-rig="crest">${a.crown}</g>
 </g>
 <g data-rig="effect">${a.effect}</g></svg>`;
}
