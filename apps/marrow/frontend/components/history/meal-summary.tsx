'use client'

import Link from 'next/link'
import { useState } from 'react'
import { ChevronRight } from 'lucide-react'
import { handleMutationError } from '@f0rge/ui/api'
import { MealIconThumb, photoHasImage, useMealThumbSrc } from '@/components/checkin/meal-icon-thumb'
import { savedMealTime } from '@/components/checkin/meal-draft'
import { MealTimeChips } from '@/components/checkin/meal-time-chips'
import { PhotoAnalysisDisclosure } from './photo-analysis-disclosure'
import { useUpdatePhotoMealTime } from '@/lib/api/hooks'
import type { Photo } from '@/lib/api/types'
import { entryLocalDate } from '@/lib/checkin/meal-time'

interface MealProps {
  photo: Photo
  date: string
  review?: boolean
}

export function MealSummary({ photo, date, review }: MealProps) {
  const { src, onError } = useMealThumbSrc(photo.id)
  const name = photo.label?.trim() || photo.dish_name || 'Meal'
  const [expanded, setExpanded] = useState(false)
  const updateMealTime = useUpdatePhotoMealTime()
  const mealTime = updateMealTime.isPending ? updateMealTime.variables.mealTime : photo.meal_time
  const time = savedMealTime(mealTime ?? null)
  return (
    <div>
      <Link className="history-meal" href={'/checkin/' + date + '?meal=' + photo.id}>
        {photoHasImage(photo) && src ? (
          // eslint-disable-next-line @next/next/no-img-element -- same-origin cookie-protected thumbnail
          <img alt="" src={src} onError={onError} width={46} height={46} />
        ) : <MealIconThumb iconKey={photo.icon_key ?? 'bowl'} />}
        <span>{name}{time && <small>{time.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}</small>}</span>
        <ChevronRight size={16} aria-hidden />
      </Link>
      {review && <details className="mb-3" onToggle={event => setExpanded(event.currentTarget.open)}>
        <summary className="cursor-pointer py-2 text-sm text-muted-foreground">Meal time and analysis</summary>
        {expanded && <div className="space-y-3 pb-3">
          <fieldset disabled={updateMealTime.isPending}>
            <MealTimeChips value={time} referenceDate={entryLocalDate(date)}
              onChange={next => updateMealTime.mutate({ photoId: photo.id, mealTime: next.toISOString() }, {
                onError: error => handleMutationError(error, 'Could not change the meal time.'),
              })} />
          </fieldset>
          <PhotoAnalysisDisclosure photoId={photo.id} photoLabel={name} photo={photo} />
        </div>}
      </details>}
    </div>
  )
}
