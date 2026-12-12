// Generated at the original resolution only when the shopper selects Fine detail.
// The normal maps and woven cloth retain their uncompressed source data.
import * as T from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { grainLeather, satinSteel, walnutVeneer } from "./finish.js";
import { random } from "./materials.js";
import { placement } from "./interior.js";

export function drawMaps() {
  const rand = random(32747892);
  function texture(w, h, draw, grain = 0) {
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d", { willReadFrequently: !!grain });
    draw(ctx, w, h);
    if (grain) {
      const im = ctx.getImageData(0, 0, w, h),
        data = im.data;
      for (let i = 0; i < data.length; i += 4) {
        const n = (rand() + rand() - 1) * grain;
        data[i] += n;
        data[i + 1] += n;
        data[i + 2] += n;
      }
      ctx.putImageData(im, 0, 0);
    }
    const map = new T.CanvasTexture(canvas);
    map.wrapS = map.wrapT = T.RepeatWrapping;
    map.anisotropy = 4;
    map.colorSpace = T.SRGBColorSpace;
    return map;
  }
  function gradient(c, x, y, u, v, stops) {
    const g = c.createLinearGradient(x, y, u, v);
    stops.forEach(([offset, color]) => g.addColorStop(offset, color));
    return g;
  }
  function wood(c, w, h) {
    c.fillStyle = "#956040";
    c.fillRect(0, 0, w, h);
    for (let n = 0; n < h * 3; n++) {
      const y = rand() * h,
        x = rand() * w,
        r = rand(),
        wide = rand() * rand();
      c.strokeStyle =
        rand() < 0.48
          ? "rgba(51,19,4," + (0.03 + r * 0.16) + ")"
          : "rgba(255,215,164," + (0.01 + r * 0.12) + ")";
      c.lineWidth = 0.2 + 5 * wide;
      c.beginPath();
      for (let i = 0; i <= w; i += 4) {
        const swell = Math.exp(-((i - w * 0.3) ** 2 + (y - h * 0.53) ** 2) / 11000) * 15;
        c.lineTo(
          i,
          y +
            2 * Math.sin(i / 90 + y * 0.04) +
            1.4 * Math.cos(i / 37 + y * 0.09) +
            swell * 0.5 +
            Math.sin((i + x) * 0.1) * 0.4,
        );
      }
      c.stroke();
    }
  }
  function parquet(c, w, h) {
    const sample = texture(512, 128, wood, 14).image;
    c.fillStyle = "#4b2d1d";
    c.fillRect(0, 0, w, h);
    c.translate(w / 2, h / 2);
    c.rotate(Math.PI / 4);
    const d = 48,
      l = d * 6;
    for (let j = -10; j <= 10; j++)
      for (let i = -42; i < 42; i++) {
        const x = (j * 12 + i) * d,
          y = -i * d;
        if (Math.abs(x) > w * 0.72 + l || Math.abs(y) > h * 0.72 + l) continue;
        for (let k = 0; k < 2; k++) {
          c.save();
          c.translate(x + k * (l + d), y);
          c.rotate((k * Math.PI) / 2);
          c.drawImage(sample, 0, rand() * 60, 512, 66, 0, 0, l - 1, d - 1);
          c.fillStyle = "rgba(40,18,8," + (0.12 + rand() * 0.32) + ")";
          c.fillRect(0, 0, l, d);
          c.fillStyle = "rgba(255,195,120,.2)";
          c.fillRect(1, 1, l - 2, 0.9);
          c.restore();
        }
      }
  }
  function rug(c, w, h) {
    c.fillStyle = "#d2bd9f";
    c.fillRect(0, 0, w, h);
    for (let i = 0; i < 9500; i++) {
      c.fillStyle = rand() > 0.42 ? "#f9eddb0f" : "#593b230d";
      c.fillRect(rand() * w, rand() * h, rand() * 70, rand() ** 3 * 16 + 1);
    }
    for (let i = 0; i < w; i += 3) {
      c.fillStyle = "#59422b1e";
      c.fillRect(i, 0, 1, h);
      c.fillStyle = "#fbebd91c";
      c.fillRect(i + 1, 0, 1, h);
    }
    for (let i = 0; i < h; i += 4) {
      c.fillStyle = rand() < 0.45 ? "#33292014" : "#fff4d824";
      c.fillRect(0, i, w, 1.5);
    }
    // Narrow woven border with a faded double line.
    for (const [d, b] of [
      [3, 5],
      [10, 2],
      [33, 1],
      [44, 6],
      [54, 2],
      [61, 1],
    ]) {
      c.strokeStyle = d % 2 ? "#553c234a" : "#fff6db80";
      c.lineWidth = b;
      c.strokeRect(d, d, w - d * 2, h - d * 2);
    }
  }
  function painting(c, w, h) {
    c.fillStyle = "#dfcbb1";
    c.fillRect(0, 0, w, h);
    // Layered impasto landscape in ochre, bone and ink.
    function bank(points, col, depth) {
      for (let i = 0; i < points.length - 1; i++) {
        const [x, y] = points[i],
          [u, v] = points[i + 1];
        for (let j = x; j < u; j += 0.55) {
          const off = y + ((v - y) * (j - x)) / (u - x);
          c.fillStyle = col;
          c.globalAlpha = 0.18 + rand() * 0.8;
          c.fillRect(j, off + (rand() - 0.5) * 8, rand() * 4 + 1, depth * (0.72 + rand() * 0.46));
        }
      }
    }
    bank(
      [
        [0, 140],
        [165, 127],
        [341, 175],
        [490, 128],
        [700, 110],
        [980, 48],
        [1024, 65],
      ],
      "#eee2cc",
      264,
    );
    bank(
      [
        [0, 212],
        [232, 271],
        [460, 280],
        [703, 250],
        [910, 208],
        [1024, 181],
      ],
      "#b17846",
      190,
    );
    bank(
      [
        [0, 161],
        [155, 222],
        [324, 288],
        [475, 295],
        [642, 327],
        [899, 354],
        [1024, 349],
      ],
      "#443525",
      197,
    );
    bank(
      [
        [0, 359],
        [221, 347],
        [390, 370],
        [600, 349],
        [826, 293],
        [1024, 251],
      ],
      "#272a23",
      80,
    );
    bank(
      [
        [0, 383],
        [310, 416],
        [699, 371],
        [1024, 376],
      ],
      "#c8ac83",
      235,
    );
    bank(
      [
        [0, 441],
        [352, 432],
        [599, 407],
        [807, 429],
        [1024, 416],
      ],
      "#ebdcc1",
      160,
    );
    for (let i = 0; i < 4000; i++) {
      c.globalAlpha = rand() * 0.17;
      c.fillStyle = rand() > 0.45 ? "#261805" : "#fffdee";
      c.fillRect(rand() * w, rand() * h, rand() ** 3 * 101, rand() ** 4 * 5);
    }
    c.globalAlpha = 1;
  }
  function garden(c, w, h) {
    c.fillStyle = gradient(c, 0, 0, 0, h, [
      [0, "#e1e9e9"],
      [0.47, "#fffae7"],
      [0.86, "#bdba82"],
      [1, "#879557"],
    ]);
    c.fillRect(0, 0, w, h);
    for (let i = 0; i < 54; i++) {
      const x = rand() * w,
        y = h * (0.25 + rand() * 0.72),
        b = rand() * 110 + 36;
      for (let k = 0; k < 210; k++) {
        const r = rand() * b,
          a = rand() * Math.PI * 2;
        c.fillStyle = ["#979d67", "#6e793c", "#e4dda6", "#394628", "#ebe5c7"][Math.floor(rand() * 5)];
        c.globalAlpha = 0.17 + rand() * 0.19;
        c.beginPath();
        c.arc(x + Math.cos(a) * r, y + Math.sin(a) * r, rand() * 17 + 3, 0, 2 * Math.PI);
        c.fill();
      }
    }
    c.globalAlpha = 1;
  }
  function spine(label, paper, foil, number) {
    const map = texture(
      768,
      88,
      (c, w, h) => {
        c.fillStyle = paper;
        c.fillRect(0, 0, w, h);
        c.fillStyle = foil;
        c.textAlign = "center";
        c.textBaseline = "middle";
        c.font = number === 1 ? "italic 45px Georgia" : "32px Georgia";
        c.fillText(label, w / 2, h / 2);
        c.font = "18px Georgia";
        c.fillText("0" + number, 56, h / 2);
        for (const x of [92, 680, 694]) c.fillRect(x, 0, 1.8, h);
      },
      17,
    );
    return map;
  }

  const walnut = walnutVeneer(),
    leather = grainLeather(),
    linen = texture(
      256,
      256,
      (c, w, h) => {
        c.fillStyle = "#eee8df";
        c.fillRect(0, 0, w, h);
        for (let i = 1; i < 256; i += 3) {
          c.fillStyle = "#968a7e55";
          c.fillRect(i, 0, 1, h);
          c.fillRect(0, i, w, 1);
        }
      },
      32,
    );
  linen.repeat.set(3, 5);
  const floor = texture(2048, 2048, parquet, 6),
    woven = texture(1536, 1280, rug, 43);
  const wall = texture(
    1024,
    512,
    (c, w, h) => {
      c.fillStyle = gradient(c, 0, 0, 0, h, [
        [0, "#a29785"],
        [0.09, "#ede7df"],
        [0.55, "#fffdfa"],
        [0.88, "#ddd4c8"],
        [1, "#918270"],
      ]);
      c.fillRect(0, 0, w, h);
      c.fillStyle = gradient(c, 0, 0, w, 0, [
        [0, "#2d16094d"],
        [0.16, "#2d160920"],
        [0.9, "#ffffff00"],
        [1, "#2d160936"],
      ]);
      c.fillRect(0, 0, w, h);
    },
    9,
  );
  const back = texture(
    256,
    512,
    (c, w, h) => {
      c.fillStyle = gradient(c, 0, 0, 0, h, [
        [0, "#efbc84"],
        [0.18, "#a87d51"],
        [0.85, "#634021"],
        [1, "#39200e"],
      ]);
      c.fillRect(0, 0, w, h);
    },
    15,
  );
  return {
    ...Object.fromEntries(
      Object.entries({ walnut, leather, steel: satinSteel() }).flatMap(([name, maps]) =>
        Object.entries(maps).map(([key, map]) => [name + key[0].toUpperCase() + key.slice(1), map]),
      ),
    ),
    linen,
    floor,
    woven,
    wall,
    back,
    ceramic: texture(
      384,
      384,
      (c, w, h) => {
        c.fillStyle = "#f9f8f6";
        c.fillRect(0, 0, w, h);
        c.fillStyle = "#6b4d3385";
        for (let i = 0; i < 510; i++) c.fillRect(w * rand(), h * rand(), 0.3 + rand(), 0.4 + rand() * 1.7);
      },
      13,
    ),
    pages: texture(
      128,
      128,
      (c, w, h) => {
        for (let y = 0; y < h; y++) {
          c.fillStyle = "hsl(32 11% " + (76 + rand() * 24) + "%)";
          c.fillRect(0, y, w, 1);
        }
      },
      10,
    ),
    bindingDark: spine("Materia", "#292622", "#eed2a4", 1),
    bindingLight: spine("F O R M   &   F I E L D", "#cfbda6", "#35261e", 2),
    outside: texture(1024, 512, garden),
    art: texture(1024, 544, painting, 30),
  };
}

// Fine detail renders the actual room into a floating-point cube once for each
// lighting mode. Hide the table while capturing its own environment.
export function liveEnvironment(renderer, scene, items, own) {
  const pmrem = own(new T.PMREMGenerator(renderer));
  const studio = new RoomEnvironment();
  try {
    scene.environment = own(pmrem.fromScene(studio, 0.025)).texture;
  } finally {
    studio.dispose();
  }
  const maps = new Map();
  const capture = own(new T.WebGLCubeRenderTarget(192, { type: T.HalfFloatType }));
  const probe = new T.CubeCamera(0.11, 18, capture);
  const [x, , z] = placement.kinita;
  probe.position.set(x, 0.31, z);
  return (evening) => {
    if (!maps.has(evening)) {
      items.kinita.visible = false;
      try {
        probe.update(renderer, scene);
        maps.set(evening, own(pmrem.fromCubemap(capture.texture)).texture);
      } finally {
        items.kinita.visible = true;
      }
    }
    return maps.get(evening);
  };
}

export function fullQuality(renderer) {
  return (width, height) => {
    const ratio = Math.min(2, devicePixelRatio, Math.sqrt(3300000 / (width * height)));
    const w = Math.max(1, Math.floor(width * ratio)),
      h = Math.max(1, Math.floor(height * ratio));
    if (renderer.domElement.width !== w || renderer.domElement.height !== h) renderer.setSize(w, h, false);
  };
}
