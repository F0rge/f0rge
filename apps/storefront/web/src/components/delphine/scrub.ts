import type { products, FlowId } from "./products";

export type Tour = (typeof products)[FlowId];

export const width = 528;
const perSheet = 12; // four columns, three rows, exploded to assembled

export function tiles(product: Tour, index: number, joined: number, neighbour: number) {
  const { media, sections, sheets: sheetCount } = product;
  const last = perSheet * sheetCount - 1;
  const frame = Math.round(joined * last * 32) / 32;
  const page = Math.floor(frame / perSheet);
  const key = (part: number, n: number) => media + "/" + sections[part].id + "-" + n + ".webp";
  const urls = [key(index, page)];
  if (page > 0) urls.push(key(index, page - 1));
  const next = page < sheetCount - 1 ? key(index, page + 1) : undefined;
  if (next) urls.push(next);
  // The next chapter enters assembled, from either scroll direction.
  if (page === sheetCount - 1 && neighbour !== index && sections[neighbour]) {
    urls.push(key(neighbour, page));
  }
  return { frame, urls, next: frame % perSheet > perSheet - 1 ? next : undefined };
}

// Damp the animation only. Never intercept wheel/touch events or animate scrollTop.
export function follow(position: number, target: number, elapsed: number) {
  const delta = target - position;
  if (Math.abs(delta) > 1 || Math.abs(delta) < .001) return target;
  return position + delta * (1 - Math.exp(-elapsed / 35));
}

type Sheet = { abort: AbortController; image?: ImageBitmap; failed?: boolean };
type Paint = (image: ImageBitmap | null, frame: number, next?: ImageBitmap) => void;

export class ScrubFrames {
  readonly product: Tour;

  constructor(product: Tour) {
    this.product = product;
  }

  // Retain compressed bytes until the shopper leaves so reversing never has
  // to revalidate a downloaded sheet. Only decode the nearest three sheets.
  private compressed = new Map<string, Blob>();
  private sheets = new Map<string, Sheet>();
  private previous?: HTMLCanvasElement;
  private wanted?: { url: string; next?: string; frame: number; paint: Paint };

  private async load(url: string) {
    const sheet: Sheet = { abort: new AbortController() };
    this.sheets.set(url, sheet);
    try {
      let blob = this.compressed.get(url);
      if (!blob) {
        const response = await fetch(url, { signal: sheet.abort.signal });
        if (!response.ok) throw new Error("Missing frame sheet");
        blob = await response.blob();
        if (sheet.abort.signal.aborted) return;
        this.compressed.set(url, blob);
      }
      const image = await createImageBitmap(blob);
      if (sheet.abort.signal.aborted) return image.close();
      sheet.image = image;
    } catch {
      if (sheet.abort.signal.aborted) return;
      sheet.failed = true;
    }
    const request = this.wanted;
    if (request?.url === url || request?.next === url) this.render();
  }

  private render() {
    const request = this.wanted;
    if (!request) return;
    const { url, next, frame, paint } = request;
    const sheet = this.sheets.get(url);
    if (!sheet?.image && !sheet?.failed) return;
    const second = next ? this.sheets.get(next)?.image : sheet.image;
    paint(sheet.image ?? null, second ? frame : Math.floor(frame), second);
  }

  private retain(urls: string[]) {
    for (const [url, sheet] of this.sheets) {
      if (urls.includes(url)) continue;
      sheet.abort.abort();
      sheet.image?.close();
      this.sheets.delete(url);
    }
  }

  request(index: number, joined: number, neighbour: number, paint: Paint) {
    const { frame, urls, next } = tiles(this.product, index, joined, neighbour);
    this.retain(urls);
    for (const url of urls) if (!this.sheets.has(url)) void this.load(url);
    this.wanted = { url: urls[0], next, frame, paint };
    // While decoding, keep the previous frame on screen. An obsolete request
    // must never repaint after a reversal, chapter change or button press.
    this.render();
  }

  // Keep one small copy of the outgoing pose across keyed section changes.
  // A direct jump can arrive before either the new still or its sheet.
  remember(canvas: HTMLCanvasElement, photo: HTMLImageElement) {
    const { height } = this.product;
    if (canvas.hidden && (!photo.complete || !photo.naturalWidth)) return;
    if (!this.previous) {
      this.previous = document.createElement("canvas");
      this.previous.width = width;
      this.previous.height = height;
    }
    this.previous.getContext("2d")?.drawImage(canvas.hidden ? photo : canvas, 0, 0, width, height);
  }

  restore(canvas: HTMLCanvasElement) {
    if (!this.previous) return false;
    canvas.getContext("2d", { alpha: false })?.drawImage(this.previous, 0, 0);
    canvas.hidden = false;
    return true;
  }

  cancel() { this.wanted = undefined; }
  dispose() {
    this.cancel();
    this.retain([]);
    this.compressed.clear();
    this.previous = undefined;
  }
}
