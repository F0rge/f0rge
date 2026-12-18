// Run with Node 24+ from web after installing Playwright Chromium.
// node scripts/render-rooms.mjs [P62698PC2 ...] regenerates the lighting and stills.
// Use the actual lazy-loaded renderer, with no server, catalogue or network.
import { mkdir, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { chromium } from "@playwright/test";
import { bakeRoom } from "./bake-rooms.mjs";
import { designs } from "../src/components/room/studies/designs.ts";

const room = resolve(import.meta.dirname, "../src/components/room");
const three = dirname(dirname(createRequire(import.meta.url).resolve("three")));
const directory = resolve(import.meta.dirname, "../public/room/studies");
const visibility = resolve(directory, "../visibility");
const requested = process.argv.slice(2);
const rooms = requested.length ? designs.filter(({ sku }) => requested.includes(sku)) : designs;
if (requested.some((id) => !rooms.some(({ sku }) => id === sku))) throw Error("Unknown primary SKU");

const args = ["--enable-unsafe-swiftshader"];
if (process.platform === "darwin") args.push("--use-angle=metal");
const browser = await chromium.launch({ args });
try {
  await mkdir(visibility, { recursive: true });
  const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, deviceScaleFactor: 1.5, reducedMotion: "reduce" });
  await page.route("**/*", (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/") {
      return route.fulfill({ contentType: "text/html", body: `
        <script type="importmap">{"imports":{"three":"/three/build/three.module.js","three/addons/":"/three/examples/jsm/"}}</script>
        <canvas style="position:fixed;inset:0;width:100%;height:100%"></canvas>` });
    }
    if (!pathname.endsWith(".js")) return route.abort();
    const path = pathname.startsWith("/three/") ? join(three, pathname.slice(7)) : join(room, pathname);
    return route.fulfill({ path });
  });

  for (const design of rooms) {
    const lighting = await bakeRoom(design);
    await page.route("**/room/visibility/" + design.sku + ".bin", route => route.fulfill({ body: lighting }), { times: 1 });
    await page.goto("http://127.0.0.1/");
    const images = await page.evaluate(async (design) => {
      const { mountStudy } = await import("/studies/stage.js");
      const canvas = document.querySelector("canvas");
      const controller = new AbortController();
      let error;
      const api = await mountStudy(canvas, { design, companion: design.companion }, "room", controller.signal,
        (reason) => { error = reason; });
      const result = {};
      // Read inside the paint callback before the WebGL drawing buffer clears.
      async function take(name, view, close = false) {
        api.focus(view, close);
        await new Promise((resolve) => requestAnimationFrame(() => {
          result[name] = canvas.toDataURL("image/webp", .87);
          resolve();
        }));
        if (error || result[name].length < 10000) throw Error("Failed to render " + design.sku + " " + name);
      }
      try {
        // The storefront can fall back to live shadows. Never publish a
        // replacement gallery if any model missed its lighting block.
        if (!api?.baked) throw Error("Incomplete baked lighting for " + design.sku);
        await take("day", "room");
        await take("detail", "primary", true);
        if (design.companion) await take("companion", "companion", true);
        api.lights(true);
        await take("evening", "room");
        return result;
      } finally {
        controller.abort();
      }
    }, design);
    const out = join(directory, design.sku);
    await mkdir(out, { recursive: true });
    await writeFile(join(visibility, design.sku + ".bin"), lighting);
    for (const [name, url] of Object.entries(images)) {
      await writeFile(join(out, name + ".webp"), Buffer.from(url.split(",")[1], "base64"));
    }
    console.log("Rendered", design.name);
  }
} finally {
  await browser.close();
}
