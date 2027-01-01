import type { ReactNode } from 'react'
import type { Tier } from './tier-pill'

export function TierBanner({ tier, children }: { tier: Tier; children: ReactNode }) {
  return (
    <p className="mb-5 text-sm leading-relaxed text-muted-foreground" data-tier={tier}>
      {children}
    </p>
  )
}
