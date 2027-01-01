'use client'

/**
 * Collapsible archived-trackers list for /customize/trackers.
 *
 * Renders nothing when archived.length is 0.
 */

import { useState } from 'react'
import { ChevronDown, Undo2 } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { RowItem } from '@/components/customize/row-item'
import { ICON_COMPONENT_MAP } from '@/components/checkin/cards/components/IconPicker'
import type { Tracker } from '@/lib/api/types'

interface ArchivedTrackersListProps {
  archived: Tracker[]
  onRestore: (tracker: Tracker) => void
}

export function ArchivedTrackersList({ archived, onRestore }: ArchivedTrackersListProps) {
  const [open, setOpen] = useState(false)
  if (archived.length === 0) return null

  return (
    <div className="mt-6">
      <Button
        variant="ghost"
        aria-expanded={open}
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex w-full items-center justify-between text-sm text-muted-foreground hover:text-foreground"
      >
        <span className="font-semibold">
          Archived ({archived.length})
        </span>
        <ChevronDown className={`size-4 transition-transform ${open ? 'rotate-180' : ''}`} />
      </Button>

      {open && (
        <div className="mt-1 divide-y border-t border-border">
          {archived.map((tracker) => {
            const IconComponent = tracker.icon ? ICON_COMPONENT_MAP[tracker.icon] : null
            return (
              <RowItem
                key={tracker.id}
                icon={
                  IconComponent ? (
                    <IconComponent className="size-4 text-muted-foreground" />
                  ) : undefined
                }
                tier="custom"
                label={tracker.name}
                meta={
                  <span className="text-sm text-muted-foreground">
                    {tracker.kind === 'counter' ? 'Counter' : 'Yes or no'}
                    {tracker.unit ? ` · ${tracker.unit}` : ''}
                  </span>
                }
                actions={
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-8 text-muted-foreground hover:text-foreground"
                    aria-label={`Restore ${tracker.name}`}
                    onClick={() => onRestore(tracker)}
                  >
                    <Undo2 className="size-3.5" />
                  </Button>
                }
                dimmed
              />
            )
          })}
        </div>
      )}
    </div>
  )
}
