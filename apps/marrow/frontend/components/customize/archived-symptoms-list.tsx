'use client'

/**
 * Collapsible archived-symptoms list for /customize/symptoms.
 *
 * Renders nothing when archived.length is 0.
 */

import { useState } from 'react'
import { ChevronDown, Undo2 } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { RowItem } from '@/components/customize/row-item'
import type { SymptomCatalogItem } from '@/lib/api/types'

interface ArchivedSymptomsListProps {
  archived: SymptomCatalogItem[]
  onRestore: (symptom: SymptomCatalogItem) => void
}

export function ArchivedSymptomsList({ archived, onRestore }: ArchivedSymptomsListProps) {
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
          {archived.map((symptom) => (
            <RowItem
              key={symptom.key}
              label={symptom.label}
              actions={
                <Button
                  variant="ghost"
                  size="icon"
                  className="size-8 text-muted-foreground hover:text-foreground"
                  aria-label={`Restore ${symptom.label}`}
                  onClick={() => onRestore(symptom)}
                >
                  <Undo2 className="size-3.5" />
                </Button>
              }
              dimmed
            />
          ))}
        </div>
      )}
    </div>
  )
}
