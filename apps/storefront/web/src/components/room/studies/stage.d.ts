import type { Study } from "./products";

export type View = "room" | "plan" | "primary" | "companion";
export type Controls = {
  readonly baked: boolean;
  lights: (evening: boolean) => void;
  focus: (view: View, close?: boolean) => void;
  orbit: (dx: number, dy: number) => void;
  zoom: (factor: number) => void;
};

export function mountStudy(
  canvas: HTMLCanvasElement,
  study: Study,
  initial: View,
  signal: AbortSignal,
  failed: () => void,
  markers: Partial<Record<"primary" | "companion", HTMLButtonElement | null>>,
): Promise<Controls | undefined>;
