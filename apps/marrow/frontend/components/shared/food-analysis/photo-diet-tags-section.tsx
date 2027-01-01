'use client'

import { Button, FetchError } from '@f0rge/ui'
import { Check, ChevronDown } from 'lucide-react'
import { handleMutationError } from '@f0rge/ui/api'
import { useDietTagCatalog } from '@/lib/api/hooks/catalogs'
import { useUpdatePhotoDietTags } from '@/lib/api/hooks/entries'
import type { Photo } from '@/lib/api/types'
import styles from '@/components/checkin/meal-logging.module.css'

interface PhotoDietTagsSectionProps {
  photo: Photo
  readOnly?: boolean
}

export function PhotoDietTagsSection({ photo, readOnly }: PhotoDietTagsSectionProps) {
  const catalog = useDietTagCatalog()
  const updateTags = useUpdatePhotoDietTags()
  const explicit = photo.diet_tags ?? []
  const derived = photo.derived_diet_tags ?? []
  const items = catalog.data ?? []
  const label = (key: string) => items.find((item) => item.key === key)?.label ?? key
  const all = [...new Set([...explicit, ...derived])]
  const options = items.filter((item) => !derived.includes(item.key) || explicit.includes(item.key))

  function toggle(key: string) {
    const dietTags = explicit.includes(key) ? explicit.filter((k) => k !== key) : [...explicit, key]
    updateTags.mutate({ photoId: photo.id, dietTags }, {
      onError: (reason) => handleMutationError(reason, 'Couldn’t update diet tags.'),
    })
  }

  if (catalog.isError) return <FetchError message="Couldn’t load diet tags." onRetry={() => void catalog.refetch()} />
  if ((!items.length || readOnly) && !all.length) return null

  return (
    <details className={styles.disclosure}>
      <summary>Diet tags <small>{all.map(label).join(', ') || 'Add tags'}</small><ChevronDown size={16} /></summary>
      <div className={styles.group}>
        {!!derived.length && <p className={styles.support}>From ingredients — {derived.map(label).join(', ')}</p>}
        {readOnly ? <p>{explicit.map(label).join(', ')}</p> :
          <div role="group" aria-label="Meal diet tags" className={styles.pills}>
            {options.map((item) => (
              <Button key={item.key} variant="ghost" type="button" disabled={updateTags.isPending}
                aria-pressed={explicit.includes(item.key)} onClick={() => toggle(item.key)}>
                <Check size={15} aria-hidden />{item.label}
              </Button>
            ))}
          </div>}
      </div>
    </details>
  )
}
