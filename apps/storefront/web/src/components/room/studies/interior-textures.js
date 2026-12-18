import * as T from "three";
import { random } from "../viewer/materials.js";

// Generated once for the room that is actually open. Keep each seeded stream
// independent so moving a book doesn't repaint a canvas or reweave the rug.
function texture(w, h, draw) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  draw(canvas.getContext("2d"), w, h);
  const map = new T.CanvasTexture(canvas);
  map.colorSpace = T.SRGBColorSpace;
  map.anisotropy = 4;
  return map;
}

function wash(c, w, h, stops, horizontal = false) {
  const gradient = c.createLinearGradient(0, 0, horizontal ? w : 0, horizontal ? 0 : h);
  for (const [t, tone] of stops) gradient.addColorStop(t, tone);
  c.fillStyle = gradient;
  c.fillRect(0, 0, w, h);
}

export function plaster() {
  return texture(768, 384, (c, w, h) => {
    wash(c, w, h, [
      [0, "#a29484"], [.15, "#f5f2ee"], [.58, "#fffdfa"], [.89, "#eae4de"], [1, "#918373"],
    ]);
    wash(c, w, h, [[0, "#2c1f1933"], [.18, "#281c1400"], [.82, "#281c1400"], [1, "#2c1f1933"]], true);
    const rand = random(16);
    for (let n = 0; n < 18000; n++) {
      c.fillStyle = n % 2 ? "#20190c05" : "#ffffff14";
      c.fillRect(w * rand(), h * rand(), 1 + rand() * 5, 1 + rand());
    }
  });
}

export function bookcase() {
  return texture(64, 256, (c, w, h) => {
    wash(c, w, h, [[0, "#ffcb81"], [.22, "#bc8855"], [.9, "#724627"], [1, "#38200f"]]);
  });
}

export function binding(light) {
  return texture(480, 72, (c, w, h) => {
    c.fillStyle = light ? "#d9c9ad" : "#28231c";
    c.fillRect(0, 0, w, h);
    c.fillStyle = light ? "#422f22" : "#efd69f";
    c.textAlign = "center";
    c.textBaseline = "middle";
    c.font = light ? "italic 34px Georgia" : "24px Georgia";
    c.fillText(light ? "Still Life" : "F O R M   &   F I E L D", w / 2, h / 2);
    for (const x of [38, 48, w - 48, w - 38]) c.fillRect(x, 0, 2, h);
  });
}

// Sample the parquet from a single sheet of quarter-sawn timber. Draw the
// diagonal field into a seamless tile rather than modelling thousands of boards.
export function parquet(seed) {
  const rand = random(seed);
  const sample = texture(512, 192, (c, w, h) => {
    c.fillStyle = "#dec0a2";
    c.fillRect(0, 0, w, h);
    for (let n = 0; n < 1300; n++) {
      const y = rand() * h, x = rand() * w;
      c.strokeStyle = n % 3 ? "#32140615" : "#ffe5bf39";
      c.lineWidth = .3 + rand() ** 3 * 2;
      c.beginPath();
      for (let i = 0; i <= w; i += 8) {
        const knot = Math.exp(-((i - 180) ** 2 + (y - 70) ** 2) / 4200);
        c.lineTo(i, y + 9 * knot + 2 * Math.cos(i * .05 + y * .23) + Math.cos(i * .16 + x));
      }
      c.stroke();
    }
  });
  const map = texture(1024, 1024, (c, w, h) => {
    c.fillStyle = "#583e2c";
    c.fillRect(0, 0, w, h);
    c.translate(w / 2, h / 2);
    c.rotate(Math.PI / 4);
    // 12 courses in the pattern and a six-to-one board.
    const d = w / (12 * Math.SQRT2), l = 6 * d;
    for (let j = -2; j <= 2; j++) for (let i = -18; i <= 18; i++) {
      const x = (j * 12 + i) * d, y = -i * d;
      if (Math.abs(x) > w * .72 + l + d || Math.abs(y) > h * .72 + l) continue;
      for (let k = 0; k < 2; k++) {
        c.save();
        c.translate(x + k * (l + d), y);
        c.rotate(k * Math.PI / 2);
        c.drawImage(sample.image, 0, rand() * 110, 512, 80, 0, 0, l - 1, d - 1);
        c.fillStyle = "rgba(40,18,8," + (.04 + .22 * rand()) + ")";
        c.fillRect(0, 0, l, d);
        c.fillStyle = "#fff8e542";
        c.fillRect(0, 1, l - 1, 1);
        c.restore();
      }
    }
  });
  map.wrapS = map.wrapT = T.RepeatWrapping;
  return map;
}

export function weave(seed, wool, oval, striped) {
  const rand = random(seed);
  return texture(1280, 1024, (c, w, h) => {
    c.fillStyle = wool;
    c.fillRect(0, 0, w, h);
    // Flecked slubs, fine warp threads and a bound double edge.
    for (let i = 0; i < 14500; i++) {
      c.fillStyle = rand() < .48 ? "#fff9e813" : "#5837170e";
      c.fillRect(w * rand(), h * rand(), 3 + rand() * 89, .6 + rand() ** 4 * 13);
    }
    for (let x = 0; x < w; x += 3) {
      c.fillStyle = "#71563d14";
      c.fillRect(x, 0, 1.1, h);
      c.fillStyle = "#fff3de21";
      c.fillRect(x + 1, 0, 1, h);
    }
    for (let y = 0; y < h; y += 3) {
      c.fillStyle = rand() > .47 ? "#fff4db22" : "#482b150d";
      c.fillRect(0, y, w, 1);
    }
    const border = striped ? [4, 12, 21, 28, 35, 44, 68] : [4, 13, 27, 38, 48, 54];
    for (const [i, inset] of border.entries()) {
      c.lineWidth = [6, 2, 1, 6, 3, 1, 2][i];
      c.strokeStyle = i % 2 ? "#fff3d97d" : "#674e3566";
      c.beginPath();
      if (oval) c.ellipse(w / 2, h / 2, w / 2 - inset, h / 2 - inset, 0, 0, 2 * Math.PI);
      else c.rect(inset, inset, w - inset * 2, h - inset * 2);
      c.stroke();
    }
  });
}

// Dry-brush mountain studies in the palette of the room. One continuous
// composition can also be hung as a pair of separately framed panels.
export function landscape(seed, { accent, timber, wall, wool }) {
  const rand = random(seed);
  return texture(1024, 576, (c, w, h) => {
    wash(c, w, h, [[0, "#d8c8b5"], [.5, "#f9eed9"], [1, wool]]);
    c.fillStyle = "#fff7e4";
    c.beginPath();
    c.arc((.24 + rand() * .52) * w, 146, 56, 0, 2 * Math.PI);
    c.fill();
    const colours = [wall, accent, timber, "#302d28", wool, "#eee3cb"];
    for (const [i, colour] of colours.entries()) {
      const phase = rand() * 6, wave = 2 + 3 * rand();
      const depth = i < 4 ? 1 : .25;
      c.fillStyle = colour;
      for (let x = 0; x <= w; x++) {
        const y = 157 + 56 * i + depth * (78 * Math.sin(phase + wave * x / w)
          + 16 * Math.sin(phase + 10 * x / w) + 2 * Math.cos(x * .13));
        c.globalAlpha = .46 + .48 * rand();
        c.fillRect(x, y + 6 * rand(), 1 + 4 * rand(), h - y);
      }
    }
    for (let i = 0; i < 9600; i++) {
      c.globalAlpha = rand() * .17;
      c.fillStyle = rand() > .52 ? "#231709" : "#fffef3";
      c.fillRect(rand() * w, rand() * h, rand() ** 2 * 116, .4 + rand() ** 4 * 6);
    }
  });
}

// Atmospheric perspective outside the sheers. Layer distant blue ridges,
// a grove of cypresses and a much softer, sunlit foreground canopy.
export function garden(seed) {
  const rand = random(seed);
  return texture(1280, 640, (c, w, h) => {
    wash(c, w, h, [[0, "#adcedd"], [.43, "#fff9df"], [.88, "#a6aa6a"], [1, "#75804d"]]);
    for (const [j, tone] of ["#c1c6be", "#a4af9c", "#838e6c"].entries()) {
      const phase = rand() * 6;
      c.fillStyle = tone;
      c.beginPath();
      c.moveTo(0, h);
      for (let x = 0; x <= w; x += 2) {
        const u = x / w + phase;
        c.lineTo(x, 280 + j * 59 + 50 * Math.cos(u * 7) + 12 * Math.sin(u * 23)
          + 6 * Math.cos(u * 49) + 4 * rand());
      }
      c.lineTo(w, h);
      c.fill();
    }
    for (let i = 0; i < 14; i++) {
      const x = rand() * w, top = 140 + rand() * 184;
      for (let n = 0; n < 130; n++) {
        const y = rand() * (510 - top);
        c.fillStyle = n % 2 ? "#3d492d35" : "#68744465";
        c.beginPath();
        c.arc(x + 26 * (rand() - .5) * Math.min(y / 65, 1), y + top, 4 + rand() * 11, 0, 2 * Math.PI);
        c.fill();
      }
    }
    const foliage = ["#344025", "#525f35", "#879453", "#b3b76d", "#dae098", "#fff3c9"];
    for (let j = 0; j < 80; j++) {
      const x = rand() * w, y = 380 + rand() * 290 + 62 * Math.sin(x / 82);
      const size = 40 + rand() * 100;
      c.globalAlpha = .31;
      for (let i = 0; i < 135; i++) {
        const a = rand() * Math.PI * 2, r = size * rand();
        const rise = Math.sin(a) * r;
        c.fillStyle = foliage[Math.floor(1.5 - 1.5 * rise / size + 3 * rand())];
        c.beginPath();
        c.arc(x + r * Math.cos(a), y + rise, 3 + 11 * rand(), 0, Math.PI * 2);
        c.fill();
      }
    }
    c.globalAlpha = 1;
    wash(c, w, h, [[0, "#ffeec25c"], [.63, "#fffce700"], [1, "#ecd09b44"]], true);
  });
}
