import { readFileSync } from "node:fs";
import { createElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { FirstoutMark } from "./firstout-mark";
import { Brand } from "./landing/illustrations";
import { StaffTabNotice } from "./staff-tab-notice";
import { WorkspaceLoader } from "./workspace-loader";

function paths(element: ReactElement) {
  return renderToStaticMarkup(element).match(/<path\b[^>]*>/g) ?? [];
}

describe("Firstout branding", () => {
  it("uses the landing page cube for the standalone mark and the loader at rest", () => {
    const cube = paths(createElement(FirstoutMark, { size: 32 }));
    expect(cube).toHaveLength(5);
    expect(paths(createElement(Brand)).slice(0, cube.length)).toEqual(cube);
    expect(paths(createElement(WorkspaceLoader))).toEqual(cube);
  });

  it("names the standalone mark but avoids repeating Firstout beside its name", () => {
    const mark = renderToStaticMarkup(createElement(FirstoutMark, { size: 48 }));
    expect(mark).toContain('role="img"');
    expect(mark).toContain('aria-label="Firstout"');
    const notice = renderToStaticMarkup(createElement(StaffTabNotice, {
      blocked: true, working: false, error: null, onContinue: () => undefined,
    }));
    expect(notice).toContain(renderToStaticMarkup(createElement(FirstoutMark, { size: 28, decorative: true })));
    expect(notice).not.toContain('aria-label="Firstout"');
  });

  it.each([
    ["apple-icon.png", "apple-touch-icon.png"],
    ["icon.png", "favicon-32.png"],
    ["favicon.ico", "favicon.ico"],
  ])("keeps the Next.js %s and public brand file identical", (app, asset) => {
    const bytes = readFileSync(new URL(`../app/${app}`, import.meta.url));
    expect(bytes.equals(readFileSync(new URL(`../../public/brand/${asset}`, import.meta.url)))).toBe(true);
  });
});
