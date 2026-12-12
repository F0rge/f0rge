// Run from apps/firstout/frontend after changing the shared SVG:
// npx ts-node -O '{"module":"CommonJS","moduleResolution":"node"}' scripts/generate-brand.tsx
import { writeFile } from "node:fs/promises";
import { renderToStaticMarkup } from "react-dom/server";
import sharp from "sharp";
import { FirstoutMark } from "../src/components/firstout-mark";

const svg = Buffer.from(renderToStaticMarkup(<FirstoutMark size={2048} />));

async function render(width: number, height: number, transparent = false, padding = 0) {
  // The wide, square SVG canvas has empty sides that can be cropped for portrait exports.
  const image = sharp(svg).resize(width - 2 * padding, height - 2 * padding, { fit: "cover" });
  if (padding) image.extend({ top: padding, bottom: padding, left: padding, right: padding, background: "white" });
  if (!transparent) image.flatten({ background: "white" });
  return image.png().toBuffer();
}

// Each ICO directory entry refers to the same PNG bytes we serve separately.
function favicon(images: Buffer[]) {
  const directory = Buffer.alloc(6 + 16 * images.length);
  directory.writeUInt16LE(1, 2);
  directory.writeUInt16LE(images.length, 4);
  let offset = directory.length;
  images.forEach((png, i) => {
    const entry = 6 + 16 * i;
    directory[entry] = png.readUInt32BE(16);
    directory[entry + 1] = png.readUInt32BE(20);
    directory.writeUInt16LE(1, entry + 4);
    directory.writeUInt16LE(32, entry + 6);
    directory.writeUInt32LE(png.length, entry + 8);
    directory.writeUInt32LE(offset, entry + 12);
    offset += png.length;
  });
  return Buffer.concat([directory, ...images]);
}

async function generate() {
  const small = await render(16, 16, true);
  const large = await render(32, 32, true);
  const ico = favicon([small, large]);
  const apple = await render(180, 180, false, 15);
  const files = {
    "src/app/icon.png": large,
    "src/app/apple-icon.png": apple,
    "src/app/favicon.ico": ico,
    "public/brand/favicon.ico": ico,
    "public/brand/favicon-16.png": small,
    "public/brand/favicon-32.png": large,
    "public/brand/apple-touch-icon.png": apple,
    "public/brand/icon-192.png": await render(192, 192, false, 16),
    "public/brand/icon-512.png": await render(512, 512, false, 43),
    "public/brand/logo.png": await render(1174, 1321),
    "public/brand/logo-transparent.png": await render(1174, 1321, true),
    "public/brand/mark-on-dark.png": await render(1013, 1134, true),
  };
  await Promise.all(Object.entries(files).map(([name, data]) => writeFile(name, data)));
}

void generate();
