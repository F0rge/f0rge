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

export function binding(light, title) {
  return texture(480, 72, (c, w, h) => {
    c.fillStyle = light ? "#d9c9ad" : "#28231c";
    c.fillRect(0, 0, w, h);
    c.fillStyle = light ? "#422f22" : "#efd69f";
    c.textAlign = "center";
    c.textBaseline = "middle";
    c.font = light ? "italic 34px Georgia" : "24px Georgia";
    c.fillText(title, w / 2, h / 2);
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

export function weave(seed, wool, oval, style, dye) {
  const rand = random(seed);
  return texture(1280, 1024, (c, w, h) => {
    c.fillStyle = wool;
    c.fillRect(0, 0, w, h);
    function band(inset, size, colour, opacity, dash = []) {
      c.globalAlpha = opacity;
      c.strokeStyle = colour;
      c.lineWidth = size;
      c.setLineDash(dash);
      c.beginPath();
      if (oval) c.ellipse(w / 2, h / 2, w / 2 - inset, h / 2 - inset, 0, 0, 2 * Math.PI);
      else c.rect(inset, inset, w - inset * 2, h - inset * 2);
      c.stroke();
    }
    const white = "#fff8dc";
    // The change in pile direction is quieter in the field than along the
    // borders. Keep the high contrast threads outside the feet of the piece.
    c.save();
    c.strokeStyle = dye;
    c.lineWidth = 4;
    c.globalAlpha = .14;
    if (style === "contour") {
      for (let i = 0; i < 32; i++) {
        c.beginPath();
        c.ellipse(.61 * w, .46 * h, 202 + 26 * i, 113 + 18 * i, -.62, 0, 2 * Math.PI);
        c.stroke();
      }
    } else if (style === "lattice" || style === "kilim") {
      const d = style === "kilim" ? 114 : 62;
      for (let x = -h; x < w + h; x += 2 * d) {
        c.beginPath();
        for (const sign of [-1, 1]) {
          c.moveTo(x, 0);
          c.lineTo(x + sign * h, h);
        }
        c.stroke();
      }
    } else if (oval) {
      for (let i = 100; i < 492; i += style === "rays" ? 35 : 12) band(i, 5, dye, .14);
    } else {
      for (let x = 0; x < w; x += 38) {
        c.fillStyle = dye;
        c.fillRect(x, 0, 2, h);
        c.fillStyle = white;
        c.fillRect(x + 2, 0, 6, h);
      }
    }
    c.restore();
    band(36, 54, dye, .22);
    band(10, 4, white, .76);
    band(19, 3, dye, .63);
    band(63, 5, dye, .46);
    band(71, 6, white, .58);
    if (style === "steps") {
      for (let i = 0; i < 4; i++) band(27 + 8 * i, 7, dye, .59, [30, 23]);
      for (let i = 0; i < 4; i++) band(84 + 12 * i, 3, dye, .34);
    } else if (style === "kilim") {
      // Continuous diamond braid with mitred corners.
      for (const [x, y, length, angle] of [[0, 0, w, 0], [w, 0, h, 1], [w, h, w, 2], [0, h, h, 3]]) {
        c.save();
        c.translate(x, y);
        c.rotate(angle * Math.PI / 2);
        const count = Math.round((length - 80) / 54), step = (length - 80) / count;
        for (let i = 0; i <= count; i++) {
          const u = 40 + step * i;
          c.fillStyle = dye;
          c.beginPath();
          c.moveTo(u - step / 2, 41);
          c.lineTo(u, 21);
          c.lineTo(u + step / 2, 41);
          c.lineTo(u, 61);
          c.fill();
          c.fillStyle = white;
          c.fillRect(u - 6, 35, 12, 12);
        }
        c.restore();
      }
    } else if (style === "rays") {
      band(42, 37, dye, .64, [6, 16]);
      band(88, 6, dye, .46);
    } else {
      const braid = style === "braid" || style === "lattice";
      band(40, 24, dye, .55, braid ? [10, 10] : [2, 5]);
      band(40, 12, white, .58, braid ? [4, 6] : []);
      if (style === "reed") {
        for (let i = 0; i < 4; i++) band(87 + i * 7, 3, dye, .44);
      }
    }
    c.globalAlpha = 1;
    // Flecked slubs, fine warp threads and a bound double edge.
    for (let i = 0; i < 14500; i++) {
      c.fillStyle = rand() < .48 ? "#fff9e822" : "#58371717";
      c.fillRect(w * rand(), h * rand(), 3 + rand() * 61, .6 + rand() ** 4 * 9);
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
    band(4, 8, dye, .59, [2, 2]);
  });
}

function ellipse(c, colour, x, y, rx, ry = rx, tilt = 0) {
  c.fillStyle = colour;
  c.beginPath();
  c.ellipse(x, y, rx, ry, tilt, 0, 2 * Math.PI);
  c.fill();
}

// One sketched bough, in coordinates local to the root. Alternate leaf
// directions and twist the blade so the ink thins out towards the tips.
function bough(c, rand, colour, x, y, angle, length) {
  c.save();
  c.translate(x, y);
  c.rotate(angle);
  c.scale(length / 400, length / 400);
  c.strokeStyle = colour;
  c.lineWidth = 3;
  c.beginPath();
  c.moveTo(0, 0);
  c.quadraticCurveTo(-47, -200, 0, -400);
  c.stroke();
  for (let i = 0; i < 13; i++) {
    const t = .19 + .067 * i, sign = i % 2 ? 1 : -1;
    const spread = sign * (34 + 48 * rand()) * (1.3 - t);
    const u = -94 * t * (1 - t), v = -400 * t;
    const h = 50 + 48 * rand();
    c.fillStyle = colour;
    c.beginPath();
    c.moveTo(u, v);
    c.quadraticCurveTo(u + spread, v - 19, u + spread, v - h);
    c.quadraticCurveTo(u + spread * .12, v - h * .72, u, v);
    c.fill();
  }
  c.restore();
}

// Paint the print as a whole before separating the framed panels. The
// botanical plates have a mount of their own inside each individual frame.
export function painting(seed, { accent, timber, wall, wool }, print, panels, dye) {
  const rand = random(seed);
  return texture(1024, 576, (c, w, h) => {
    const ink = "#2d302a", paper = "#f4ead6";
    wash(c, w, h, [[0, "#e4d7bf"], [.5, paper], [1, wool]]);
    if (print === "fronds") {
      const width = w / panels;
      for (let i = 0; i < panels; i++) {
        c.save();
        c.translate(i * width, 0);
        c.beginPath();
        c.rect(28, 36, width - 56, h - 72);
        c.clip();
        c.fillStyle = i % 2 ? dye : wall;
        c.fillRect(0, 0, width, h);
        ellipse(c, i % 2 ? accent : paper, width * .59, 202, Math.min(152, width * .287));
        const count = panels === 1 ? 4 : 2;
        for (let j = 0; j < count; j++) {
          const x = width * ((j + .5) / count);
          bough(c, rand, j % 2 ? "#565e40" : i % 2 ? paper : ink,
            x, 578, (rand() - .5) * .63, 326 + rand() * 157);
        }
        c.restore();
      }
    } else if (print === "arches") {
      const width = w / panels;
      for (let i = 0; i < panels; i++) {
        c.save();
        c.translate((i + .5) * width, 0);
        if (i % 2) { c.translate(0, h); c.rotate(Math.PI); }
        const r = width * .35;
        c.fillStyle = [dye, wall, accent][i];
        c.beginPath();
        c.arc(0, 290, r, Math.PI, 0);
        c.lineTo(r, h);
        c.lineTo(-r, h);
        c.fill();
        ellipse(c, i % 2 ? ink : accent, -r * .58, 181, 82);
        for (let n = 0; n < 9; n++) {
          c.strokeStyle = i % 2 ? timber : paper;
          c.lineWidth = 4;
          const radius = r * (.19 + .072 * n);
          c.beginPath();
          c.moveTo(-radius, h);
          c.arc(0, 337, radius, Math.PI, 0);
          c.lineTo(radius, h);
          c.stroke();
        }
        c.restore();
      }
    } else if (print === "eclipse") {
      ellipse(c, accent, 353, 245, 196);
      ellipse(c, dye, 705, 375, 264, 139, -.24);
      ellipse(c, ink, 240, 470, 364, 131, .27);
      for (let i = 0; i < 18; i++) {
        c.strokeStyle = "#dbb975";
        c.lineWidth = 4;
        c.beginPath();
        c.ellipse(611, 252, 290 + i * 7, 136 + i * 7, -.52, 0, Math.PI * 2);
        c.stroke();
      }
    } else {
      const grove = print === "grove";
      ellipse(c, grove ? "#fdf4d4" : "#dfab70", 230 + 510 * rand(), 159, 78);
      const colours = grove ? [wall, "#a29b70", dye, "#474e36", wool] : [wall, "#809795", "#465f62", paper, timber];
      for (const [i, colour] of colours.entries()) {
        const phase = rand() * 6, wave = 2 + 3 * rand();
        c.fillStyle = colour;
        for (let x = 0; x <= w; x++) {
          const y = 185 + 73 * i + (grove || i === 4 ? 1 : .24) * (65 * Math.sin(phase + wave * x / w)
            + 13 * Math.sin(phase + 10 * x / w) + 2 * Math.cos(x * .13));
          c.globalAlpha = .46 + .48 * rand();
          c.fillRect(x, y + 6 * rand(), 1 + 4 * rand(), h - y);
        }
        if (grove && i === 2) {
          c.globalAlpha = .96;
          for (const x of [126, 171, 209, 364, 753, 812, 850]) {
            const rise = 95 + rand() * 210;
            ellipse(c, ink, x, 404 - rise / 2, 12 + rand() * 13, rise / 2, .08 * (rand() - .5));
          }
        }
      }
      if (!grove) {
        for (let n = 0; n < 166; n++) {
          c.fillStyle = "#fffbde64";
          c.fillRect(rand() * w, 319 + rand() * 110, rand() * 138, .7 + rand() * 3);
        }
      }
    }
    for (let i = 0; i < 7700; i++) {
      c.globalAlpha = rand() * .15;
      c.fillStyle = rand() > .52 ? "#231709" : "#fffef3";
      c.fillRect(rand() * w, rand() * h, rand() ** 2 * 87, .4 + rand() ** 4 * 6);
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
    for (let i = 0; i < 9; i++) {
      const x = rand() * w, top = 76 + rand() * 241;
      for (let n = 0; n < 130; n++) {
        const y = rand() * (510 - top);
        c.fillStyle = n % 2 ? "#263f2f56" : "#56684088";
        c.beginPath();
        c.arc(x + 26 * (rand() - .5) * Math.min(y / 65, 1), y + top, 4 + rand() * 11, 0, 2 * Math.PI);
        c.fill();
      }
    }
    // A lower hedge and two asymmetrical trees keep the middle of the
    // opening luminous. Paint the shaded leaf clusters before the sunlit tips.
    const foliage = seed % 3
      ? ["#1e3226", "#384b2b", "#66753a", "#9eac57", "#d0d376", "#f7e6a8"]
      : ["#1c3229", "#334c3a", "#536b48", "#8e9f64", "#b3c18a", "#eee1b2"];
    function crown(x, y, size) {
      c.globalAlpha = .58;
      for (let i = 0; i < 81; i++) {
        const a = rand() * Math.PI * 2, r = size * Math.sqrt(rand());
        const rise = Math.sin(a) * r;
        const tint = Math.floor(1.5 - 1.5 * rise / size + 3 * rand());
        ellipse(c, foliage[tint], x + r * Math.cos(a), y + rise, 3 + 9 * rand(), 2 + 5 * rand(), a);
      }
    }
    for (let j = 0; j < 66; j++) {
      const x = rand() * w;
      crown(x, 476 + rand() * 190 + 62 * Math.sin(x / 82), 40 + rand() * 100);
    }
    for (const sign of [-1, 1]) {
      const x = w * (.5 + sign * (.25 + rand() * .1));
      const y = 124 + rand() * 196;
      c.strokeStyle = "#473f2c";
      for (let j = 0; j < 9; j++) {
        const dx = (rand() - .5) * 410, top = y + rand() * 156;
        c.globalAlpha = .72;
        c.lineWidth = 2 + 4 * rand();
        c.beginPath();
        c.moveTo(x, h + 18);
        c.quadraticCurveTo(x + dx * .12, top + 60, x + dx, top);
        c.stroke();
        for (let i = 0; i < 3; i++) crown(x + dx + rand() * 69 - 34, top - rand() * 73, 42 + rand() * 58);
      }
    }
    c.globalAlpha = 1;
    // Let the garden fall out of focus behind the voile, with just a few
    // pinpoints of sun coming through at the tops of the shrubs.
    c.filter = "blur(3px)";
    c.drawImage(c.canvas, 0, 0);
    c.filter = "none";
    for (let i = 0; i < 215; i++) {
      ellipse(c, "#ffffd944", rand() * w, 366 + rand() * 224, 1 + rand() ** 2 * 6);
    }
    wash(c, w, h, [[0, "#ffeec25c"], [.63, "#fffce700"], [1, "#ecd09b44"]], true);
  });
}
