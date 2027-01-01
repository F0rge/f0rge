'use client'

import { Button } from '@f0rge/ui'
import { Check, ChevronDown } from 'lucide-react'
import type { Entry, DietTagCatalogItem } from '@/lib/api/types'
import { dietFlagIngredientCount, dietFlagIngredientLabel, dietFlagPillCount } from './diet-flag-pill-count'
import styles from '../../meal-logging.module.css'

export interface DietRiskSectionProps {
  existingEntry?: Entry | null
  existingPhotos: Entry['photos']
  dietRisk: string
  onToggle: (key: string) => void
  catalog: DietTagCatalogItem[]
  catalogLoading: boolean
}

export function DietRiskSection({
  existingEntry, existingPhotos, dietRisk, onToggle, catalog, catalogLoading,
}: DietRiskSectionProps) {
  const signal = existingEntry?.photo_signal
  const allPhotos = existingPhotos.every((photo) => photo.has_image ?? photo.filename !== null)
  const unit = allPhotos ? 'photo' : 'meal'
  const derived = signal?.flags ?? []
  const manual = dietRisk.split(',').filter(Boolean)
  const label = (key: string) => catalog.find((tag) => tag.key === key)?.label ?? key
  const tags = Array.from(new Set([...derived, ...manual]))
  const options = catalog.filter((item) => !derived.includes(item.key) || manual.includes(item.key))
  if (catalogLoading) return <div role="status" className={styles.loading}>Loading diet tags…</div>
  if (!tags.length && !options.length) return null

  return (
    <details className={styles.disclosure}>
      <summary>Diet tags <small>{tags.map(label).join(', ') || 'Add tags'}</small><ChevronDown size={16} /></summary>
      {signal && derived.length > 0 && (
        <div className={styles.origins}>
          <p>
            {existingPhotos.length} {unit}{existingPhotos.length === 1 ? '' : 's'}
            {', '}{dietFlagIngredientLabel(dietFlagIngredientCount(signal))}
          </p>
          {derived.map((key) => {
            const count = dietFlagPillCount(key, signal)
            const sources = signal.sources[key]?.join(', ')
            return (
              <div key={key} title={`${count} ingredient${count === 1 ? '' : 's'}: ${sources ?? ''}`}>
                <span>{label(key)}{sources && ': ' + sources}</span>
                <span>{count} {count === 1 ? 'ingredient' : 'ingredients'}</span>
              </div>
            )
          })}
        </div>
      )}
      {options.length > 0 && (
        <div className={styles.group} role="group" aria-label="Additional tags for the day">
          {derived.length > 0 && <p>Additional tags for the day</p>}
          <div className={styles.pills}>
            {options.map((item) => (
              <Button key={item.key} variant="ghost" type="button" aria-pressed={manual.includes(item.key)}
                onClick={() => onToggle(item.key)}>
                <Check size={15} aria-hidden />{item.label}
              </Button>
            ))}
          </div>
        </div>
      )}
    </details>
  )
}
