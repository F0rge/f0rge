import { useId } from 'react'

export function Horizon({ level }: { level: number }) {
  const id = useId()
  const cy = [35.6, 31.5, 26, 20, 14][level]
  return (
    <svg className="horizon" viewBox="0 0 56 40" fill="none" aria-hidden="true">
      <defs>
        <clipPath id={id}>
          <rect width="56" height="27" />
        </clipPath>
      </defs>
      <path d="M5 30H51" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
      <g clipPath={'url(#' + id + ')'}>
        <circle className="disc" cx="28" cy={cy} r="12" fill="currentColor" />
      </g>
      {level === 4 && (
        <g stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
          <path d="M11 16H7m42 0h-4M13 8l-3-2m33 2 3-2" />
        </g>
      )}
    </svg>
  )
}
