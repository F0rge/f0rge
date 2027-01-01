'use client'

import { ChevronRight } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { usePhotoAnalysis } from '@/lib/api/hooks'
import type { Photo } from '@/lib/api/types'
import { mealClock, savedMealTime } from '../../meal-draft'
import { photoHasImage } from '../../meal-icon-thumb'
import { MealThumbnail } from '../../meal-thumbnail'
import styles from '../../meal-logging.module.css'

interface MealCardProps {
  photo: Photo
  onOpen: (photoId: number) => void
  tagLabel: (key: string) => string
}

export function MealCard({ photo, onOpen, tagLabel }: MealCardProps) {
  const sharedMeal = photo.source_photo_id != null || photo.tagged_by_handle != null
  const { data: analysis, isError } = usePhotoAnalysis(photo.id, { sharedMeal })
  const title = photo.label?.trim() || analysis?.dish_name || photo.dish_name || 'Untitled meal'
  const time = savedMealTime(photo.meal_time)
  const status = analysis?.status
  const tags = Array.from(new Set([...(photo.derived_diet_tags ?? []), ...(photo.diet_tags ?? [])]))
  const people = photo.tagged_by_handle ? 'Tagged by @' + photo.tagged_by_handle :
    photo.tagged_with_handles?.map((handle) => '@' + handle).join(', ')
  let summary = tags.map(tagLabel).join(', ') || analysis?.ingredients.slice(0, 3).map((ing) => ing.name).join(', ')
  if (isError) summary = 'Couldn’t load analysis'
  else if (status === 'failed') summary = 'Analysis failed'
  else if (status === 'pending' || status === 'analyzing') summary = 'Analyzing ingredients…'
  else if (status === 'needs_review' || status === 'complete') summary = 'Review ingredients'
  else if (!analysis && sharedMeal) summary = 'Waiting for analysis…'

  return (
    <Button type="button" variant="ghost" className={styles.row} onClick={() => onOpen(photo.id)}
      aria-haspopup="dialog">
      <MealThumbnail photoId={photo.id} hasImage={photoHasImage(photo)} iconKey={photo.icon_key} />
      <span className={styles.title}>
        <strong>{title}</strong>
        {(summary || people) && <small>{[summary, people].filter(Boolean).join(' · ')}</small>}
      </span>
      {time && <time dateTime={time.toISOString()}>{mealClock(time)}</time>}
      <ChevronRight className="size-4" aria-hidden />
    </Button>
  )
}
