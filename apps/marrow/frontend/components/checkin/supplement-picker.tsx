'use client'

import Link from 'next/link'
import { Check } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { useSupplementCatalog } from '@/lib/api/hooks'

interface SupplementPickerProps {
  value: string
  onChange: (value: string) => void
}

export function SupplementPicker({ value, onChange }: SupplementPickerProps) {
  const { data: catalog = [], isLoading, isError, refetch } = useSupplementCatalog(false)
  const selected = new Set(
    value
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean),
  )
  const active = catalog.filter((s) => !s.archived)
  if (isLoading) return <p role="status">Loading supplements…</p>
  if (isError) return <FetchError message="Couldn’t load supplements." onRetry={() => void refetch()} />
  if (!active.length)
    return (
      <Link className="day-context-link" href="/customize/catalogs">
        Choose supplements
      </Link>
    )
  return (
    <div className="supplement-picker">
      <div>
        <span>Supplements taken</span>
        <Button
          type="button"
          variant="ghost"
          onClick={() => onChange(active.map((item) => item.key).join(','))}
        >
          All
        </Button>
        <Button type="button" variant="ghost" onClick={() => onChange('')}>
          None
        </Button>
      </div>
      <div role="group" aria-label="Supplements taken">
        {active.map((item) => (
          <Button
            variant="ghost"
            key={item.key}
            aria-pressed={selected.has(item.key)}
            onClick={() => {
              if (selected.has(item.key)) selected.delete(item.key)
              else selected.add(item.key)
              onChange([...selected].join(','))
            }}
          >
            {selected.has(item.key) && <Check />}
            {item.label}
          </Button>
        ))}
      </div>
    </div>
  )
}
