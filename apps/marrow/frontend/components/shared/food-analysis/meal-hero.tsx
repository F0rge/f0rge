'use client'

import { useEffect, useRef, useState } from 'react'
import { Button } from '@f0rge/ui'
import type { Photo } from '@/lib/api/types'
import { MealThumbnail } from '@/components/checkin/meal-thumbnail'
import { photoHasImage } from '@/components/checkin/meal-icon-thumb'
import { useMealPhotoGestures } from '@/components/checkin/meal-photo-gestures'
import { mealClock, savedMealTime } from '@/components/checkin/meal-draft'
import styles from '@/components/checkin/meal-logging.module.css'
import images from '@/components/checkin/meal-editor.module.css'

interface MealHeroProps {
  photo: Photo
  photos: Photo[]
  onSelect: (id: number) => void
  onDismiss: () => void
}

export function MealHero({ photo, photos, onSelect, onDismiss }: MealHeroProps) {
  const [full, setFull] = useState(false)
  const active = useRef<HTMLButtonElement>(null)
  const index = photos.findIndex((item) => item.id === photo.id)
  const hasImage = photoHasImage(photo)

  useEffect(() => {
    active.current?.scrollIntoView({ block: 'nearest', inline: 'center' })
  }, [photo.id])

  function navigate(offset: number) {
    const next = photos[index + offset]
    if (next) onSelect(next.id)
  }

  const gestures = useMealPhotoGestures(navigate, () => setFull(!full), onDismiss)

  return (
    <div className={styles.panel}>
      {photos.length > 1 && <div role="group" aria-label="Meals" className={images.strip}>
        {photos.map((item, n) => {
          const selected = n === index
          const time = savedMealTime(item.meal_time)
          const title = item.label || item.dish_name || `Meal ${n + 1}`
          return (
            <Button type="button" variant="ghost" key={item.id} aria-pressed={selected}
              aria-label={time ? `${title} at ${mealClock(time)}` : title}
              ref={selected ? active : undefined} onClick={() => { if (!selected) onSelect(item.id) }}>
              <MealThumbnail photoId={item.id} hasImage={photoHasImage(item)} iconKey={item.icon_key} />
            </Button>
          )
        })}
      </div>}
      {hasImage ? (
        <Button type="button" variant="ghost" className={images.hero} aria-pressed={full}
          aria-label="Show full meal photo" {...gestures}>
          <MealThumbnail photoId={photo.id} hasImage iconKey={photo.icon_key}
            alt={photo.label || photo.dish_name || 'Meal photo'} full />
        </Button>
      ) : <MealThumbnail className={images.recipe} iconKey={photo.icon_key} full />}
    </div>
  )
}
