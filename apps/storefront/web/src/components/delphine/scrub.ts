import type { products, FlowId } from "./products";

export type Tour = (typeof products)[FlowId];

export const width = 1920;
export const perPack = 12;

// Each pack has twelve little-endian uint32 lengths followed by that many
// complete WebPs. Slice the compressed bytes so decoding one pose never
// allocates a 12-frame HD bitmap.
export async function unpack(blob: Blob) {
  let offset = perPack * 4;
  const header = new DataView(await blob.slice(0, offset).arrayBuffer());
  const frames: Blob[] = [];
  for (let i = 0; i < perPack; i++) {
    const size = header.getUint32(i * 4, true);
    if (!size || offset + size > blob.size) throw new Error("Invalid frame length");
    frames.push(blob.slice(offset, offset + size, "image/webp"));
    offset += size;
  }
  if (offset !== blob.size) throw new Error("Unexpected frame data");
  return frames;
}

type Position = { index: number; frame: number; direction: number };

export function framePlan(product: Tour, index: number, joined: number, neighbour: number, previous?: Position) {
  const { media, sections, sheets } = product;
  const last = perPack * sheets - 1;
  const frame = Math.round(joined * last);
  const direction = previous?.index === index
    ? Math.sign(frame - previous.frame) || previous.direction
    : frame > last / 2 ? -1 : 1;
  // The first pack spans the entire movement at the same resolution.
  // Remaining packs fill the gaps in order, without duplicating any frames.
  const url = (part: number, page: number) => media + "/" + sections[part].id + "-hd-" + page + ".bin";
  const pose = (part: number, n: number) => {
    const group = Math.floor(n / sheets);
    const offset = n % sheets === 0 ? group : perPack + n - group - 1;
    return {
      index: part, frame: n, key: part * (last + 1) + n,
      url: url(part, Math.floor(offset / perPack)), slot: offset % perPack,
    };
  };
  const page = Math.max(1, Math.floor((frame - Math.floor(frame / sheets) - 1) / perPack) + 1);
  const urls = [url(index, 0)];
  // Give the first visit one chapter-wide download before interaction.
  if (frame > 0) urls.push(url(index, page));
  const ahead = page + direction;
  if (frame > 0 && ahead > 0 && ahead < sheets) urls.push(url(index, ahead));
  const nearby = [frame, frame + direction, frame + 2 * direction, frame - direction]
    .filter((n) => n >= 0 && n <= last).map((n) => pose(index, n))
    .filter((item) => urls.includes(item.url));
  // The adjoining chapter enters assembled, from either scroll direction.
  if (page === sheets - 1 && neighbour !== index && sections[neighbour]) {
    const entry = pose(neighbour, last);
    urls.push(entry.url);
    nearby.splice(3, 1, entry);
  }
  const sample = (direction > 0 ? Math.floor : Math.ceil)(frame / sheets) * sheets;
  const fallback = sample <= last && sample !== frame ? pose(index, sample) : undefined;
  return { index, frame, direction, urls, nearby, fallback };
}

// Damp the animation only. Never intercept wheel/touch events or animate scrollTop.
export function follow(position: number, target: number, elapsed: number) {
  const delta = target - position;
  if (Math.abs(delta) > 1 || Math.abs(delta) < .001) return target;
  return position + delta * (1 - Math.exp(-elapsed / 35));
}

type Pack = { abort: AbortController; frames?: Blob[] | null };
type Plan = ReturnType<typeof framePlan>;
type Pose = Plan["nearby"][number];
type Paint = (image: ImageBitmap | null, frame: number) => void;

export class ScrubFrames {
  readonly product: Tour;

  constructor(product: Tour) {
    this.product = product;
  }

  private opening = Promise.resolve();
  private packs = new Map<string, Pack>();
  private images = new Map<number, ImageBitmap | null>();
  private decoding = new Set<number>();
  private previous?: HTMLCanvasElement;
  private plan?: Plan;
  private paint?: Paint;
  private next?: number;

  // Give the first pack a head start, but never let a stalled connection
  // block the exact pose or the player's video indefinitely.
  private async startChapter(url: string) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const timeout = new Promise<void>((resolve) => { timer = setTimeout(resolve, 1500); });
    await Promise.race([this.load(url), timeout]);
    clearTimeout(timer);
  }

  private async load(url: string, after?: Promise<void>) {
    const pack: Pack = { abort: new AbortController() };
    this.packs.set(url, pack);
    if (after) await after;
    if (pack.abort.signal.aborted) return;
    try {
      const response = await fetch(url, {
        signal: pack.abort.signal,
        priority: url.endsWith("-hd-0.bin") ? "high" : "auto",
      });
      if (!response.ok) throw new Error("Missing frame pack");
      pack.frames = await unpack(await response.blob());
    } catch {
      pack.frames = null;
    }
    if (!pack.abort.signal.aborted) this.render();
  }

  private async decode(pose: Pose, blob: Blob) {
    this.decoding.add(pose.key);
    let image: ImageBitmap | null = null;
    try {
      image = await createImageBitmap(blob);
      if (image.width !== width || image.height !== this.product.height) {
        image.close();
        image = null;
      }
    } catch {
      // The HD still remains available when this browser cannot decode a frame.
    }
    this.decoding.delete(pose.key);
    const plan = this.plan;
    const valid = this.packs.get(pose.url)?.frames?.[pose.slot] === blob;
    // A fast swipe can outrun the decoder. While moving in one direction,
    // a completed pose can advance the artwork, but never backtrack, cross
    // a chapter boundary or supersede a newer pose after a reversal.
    if (valid && image && this.paint && this.next !== undefined && plan?.index === pose.index &&
        (pose.frame - this.next) * plan.direction >= 0 && (plan.frame - pose.frame) * plan.direction > 0) {
      this.next = pose.frame + plan.direction;
      this.paint(image, pose.frame);
    }
    if (valid && plan?.nearby.some(({ key }) => key === pose.key)) this.images.set(pose.key, image);
    else image?.close();
    this.render();
  }

  private render() {
    const plan = this.plan;
    if (!plan) return;
    const { fallback } = plan;
    // Always pick work from the latest request. Two in-flight decodes and
    // at most four cached poses keep memory bounded even on a long fling.
    for (const pose of plan.nearby) {
      if (this.images.has(pose.key) || this.decoding.has(pose.key)) continue;
      const frames = this.packs.get(pose.url)?.frames;
      if (frames === null) this.images.set(pose.key, null);
      else if (frames && this.decoding.size < 2) void this.decode(pose, frames[pose.slot]);
    }
    const image = this.images.get(plan.nearby[0].key);
    if (image === undefined && fallback && this.paint && this.next !== undefined &&
        (fallback.frame - this.next) * plan.direction >= 0) {
      const interim = this.images.get(fallback.key);
      if (interim) {
        this.next = fallback.frame + plan.direction;
        this.paint(interim, fallback.frame);
      }
    }
    if (image === undefined || !this.paint) return;
    this.next = plan.frame + plan.direction;
    this.paint(image, plan.frame);
    this.paint = undefined;
  }

  request(index: number, joined: number, neighbour: number, paint: Paint) {
    const plan = framePlan(this.product, index, joined, neighbour, this.plan);
    if (this.next === undefined || this.plan?.index !== index || plan.direction !== this.plan.direction) {
      this.next = plan.frame;
    }
    this.plan = plan;
    this.paint = paint;
    // Keep an interim HD pose in the direction of travel while the exact pack loads.
    if (plan.fallback && (plan.fallback.frame - this.next) * plan.direction >= 0 &&
        this.packs.get(plan.nearby[0].url)?.frames === undefined &&
        !plan.nearby.some((item) => item.key === plan.fallback?.key)) {
      plan.nearby.splice(1, 0, plan.fallback);
      plan.nearby.length = Math.min(4, plan.nearby.length);
    }
    for (const [key, image] of this.images) {
      if (plan.nearby.some((pose) => pose.key === key)) continue;
      image?.close();
      this.images.delete(key);
    }
    // Keep compressed packs for the current chapter and its next seam.
    for (const url of plan.urls) {
      const pack = this.packs.get(url);
      if (pack) {
        this.packs.delete(url);
        this.packs.set(url, pack);
      } else if (url === plan.urls[0]) {
        this.opening = this.startChapter(url);
      } else void this.load(url, this.opening);
    }
    for (const [url, pack] of this.packs) {
      if (plan.urls.includes(url) || (pack.frames && this.packs.size <= this.product.sheets + 1)) continue;
      pack.abort.abort();
      this.packs.delete(url);
    }
    this.render();
    return this.opening;
  }

  // Reuse the outgoing canvas for the handoff so changing chapters doesn't
  // allocate a third full-size drawing surface.
  remember(canvas: HTMLCanvasElement, photo: HTMLImageElement) {
    if (canvas.hidden) {
      if (!photo.complete || !photo.naturalWidth) return;
      const ctx = canvas.getContext("2d", { alpha: false });
      if (!ctx) return;
      ctx.drawImage(photo, 0, 0, width, this.product.height);
    }
    this.previous = canvas;
  }

  restore(canvas: HTMLCanvasElement) {
    if (!this.previous) return false;
    const ctx = canvas.getContext("2d", { alpha: false });
    if (!ctx) return false;
    ctx.drawImage(this.previous, 0, 0);
    delete canvas.dataset.frame;
    this.previous = undefined;
    canvas.hidden = false;
    return true;
  }

  cancel() {
    this.paint = undefined;
    this.next = undefined;
  }
  dispose() {
    this.cancel();
    this.plan = undefined;
    for (const pack of this.packs.values()) pack.abort.abort();
    for (const image of this.images.values()) image?.close();
    this.packs.clear();
    this.images.clear();
    this.previous = undefined;
  }
}
