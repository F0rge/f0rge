import type { ReactNode } from "react";

// The loader animates the two top corners of the white opening.
export function brandAperturePath(brow = 0) {
  return `M13 ${46.5 + 7 * brow}L31.5 ${57.1 - 2.5 * brow}V78.7L13 68Z`;
}

export function BrandCube({ aperture }: { aperture?: ReactNode }) {
  return (
    <g>
      <path d="M.4 25.4L44 .2 87.6 25.4 44 51Z" fill="#76b6ff" />
      <path d="M44 50.3L87.6 25.4V75.8L44 101Z" fill="#0f62fe" />
      <path d="M.4 25.4L44 50.3V101L.4 75.8Z" fill="#092766" />
      {aperture ?? <path d={brandAperturePath()} fill="white" />}
      <path d="M50 68L67.5 57.9V49.1L83 53.6 67.5 76V67.2L50 77.3Z" fill="white" />
    </g>
  );
}

export function FirstoutMark({ size, decorative = false }: { size: number; decorative?: boolean }) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 88 102"
      width={size}
      height={size}
      role={decorative ? undefined : "img"}
      aria-label={decorative ? undefined : "Firstout"}
      aria-hidden={decorative || undefined}
    >
      <BrandCube />
    </svg>
  );
}
