import { readFile } from "node:fs/promises";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { products } from "./products";
import { perPack, unpack, width } from "./scrub";

// A larger canvas alone cannot fix a low-resolution source. Read the actual
// lossy WebP (VP8) dimensions in every deployed pack, including both endpoints.
describe.each(Object.values(products))("$name motion artwork", (product) => {
  for (const section of product.sections) {
    it(`supplies HD frames throughout ${section.name}`, async () => {
      for (let page = 0; page < product.sheets; page++) {
        const url = `${product.media}/${section.id}-hd-${page}.bin`;
        const file = path.join(import.meta.dirname, "../../../public", url);
        const frames = await unpack(new Blob([new Uint8Array(await readFile(file))]));
        expect(frames).toHaveLength(perPack);
        for (const [offset, frame] of frames.entries()) {
          const header = Buffer.from(await frame.slice(0, 30).arrayBuffer());
          const label = `${url}, slot ${offset}`;
          expect(header.toString("ascii", 8, 16), label).toBe("WEBPVP8 ");
          expect(header.readUInt32LE(4) + 8, label).toBe(frame.size);
          expect(header.readUInt16LE(26) & 0x3fff, label).toBe(width);
          expect(header.readUInt16LE(28) & 0x3fff, label).toBe(product.height);
        }
      }
    });
  }
});
