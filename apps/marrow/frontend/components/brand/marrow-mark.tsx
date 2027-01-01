import { cn } from '@f0rge/ui'

export function InkRings() {
  return (
    <>
      <path fill="none" stroke="var(--ring-outer)" strokeWidth="8" strokeLinecap="round" strokeLinejoin="round" d="M83 31C98 59 79 87 49 91C25 94 7 77 9 53S25 10 51 9C64 8 77 18 83 31Z"/>
      <path fill="none" stroke="var(--ring-inner)" strokeWidth="8" strokeLinecap="round" strokeLinejoin="round" d="M68 39C77 57 66 73 49 74C32 75 24 65 26 52S37 26 50 26Q62 26 68 39Z"/>
      <circle cx="49" cy="50" r="11" fill="var(--ring-centre)"/>
    </>
  )
}

export function MarrowMark({ className, size = 24 }: { className?: string; size?: number }) {
  return (
    <svg viewBox="0 0 100 100" role="img" aria-label="Marrow"
      width={size} height={size} className={cn('shrink-0', className)}>
      <InkRings />
    </svg>
  )
}
