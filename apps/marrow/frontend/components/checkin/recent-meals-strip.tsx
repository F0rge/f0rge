'use client'

import { ArrowRight } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { useRecentMeals } from '@/lib/api/hooks'
import type { RecentMeal } from '@/lib/api/types'
import { recentStripMeals } from './meal-draft'
import { MealThumbnail } from './meal-thumbnail'
import styles from './meal-logging.module.css'

interface RecentMealsStripProps {
  date: string
  busy: boolean
  onBrowse: () => void
  onRepeat: (meal: RecentMeal) => void
}

export function RecentMealsStrip({ date, busy, onBrowse, onRepeat }: RecentMealsStripProps) {
  const { data = [] } = useRecentMeals(100)
  const meals = recentStripMeals(data, date)
  if (!meals.length) return null

  return (
    <div className={styles.recent}>
      <div className={styles.flex}>
        <strong>Log again</strong>
        <Button type="button" variant="ghost" className={styles.link} disabled={busy} onClick={onBrowse} aria-haspopup="dialog">
          See all<ArrowRight />
        </Button>
      </div>
      <div className={styles.recentGrid}>
        {meals.map((meal) => (
          <Button type="button" key={meal.source_photo_id} variant="ghost" disabled={busy}
            aria-label={`Log ${meal.dish_name} again`} onClick={() => onRepeat(meal)}>
            <MealThumbnail photoId={meal.source_photo_id} hasImage={meal.has_image !== false} iconKey={meal.icon_key} />
            <span>{meal.dish_name}</span>
          </Button>
        ))}
      </div>
    </div>
  )
}
