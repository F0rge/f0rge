import { ChevronDown, ChevronUp } from 'lucide-react'
import { Button, CardHeader } from '@f0rge/ui'
import { TierPill, type Tier } from '@/components/customize/tier-pill'

interface CheckinCardHeaderProps {
  title: string
  tier?: Tier
  progress?: string
  collapsed: boolean
  onToggleCollapsed: () => void
}

export function CheckinCardHeader({
  title,
  tier,
  progress,
  collapsed,
  onToggleCollapsed,
}: CheckinCardHeaderProps) {
  return (
    <CardHeader className="part-header">
      <h2 tabIndex={-1}>{title}</h2>
      {progress && <span className="ml-auto text-sm text-muted-foreground">{progress}</span>}
      {tier !== undefined && (
        <span className="sr-only">
          <TierPill tier={tier} />
        </span>
      )}
      <Button
        type="button"
        className="fold lg:hidden"
        size="icon"
        variant="ghost"
        onClick={onToggleCollapsed}
        aria-expanded={!collapsed}
        aria-label={(collapsed ? 'Show ' : 'Hide ') + title}
      >
        {collapsed ? <ChevronDown /> : <ChevronUp />}
      </Button>
    </CardHeader>
  )
}
