import type { Study } from "./products";

export type View = "room" | "plan" | "primary" | "companion";
export type Controls = {
  focus: (view: View) => void;
  orbit: (dx: number, dy: number) => void;
  zoom: (factor: number) => void;
};

export function mountStudy(
  canvas: HTMLCanvasElement,
  study: Study,
  initial: View,
  signal: AbortSignal,
  failed: () => void,
): Promise<Controls | undefined>;
