import { Button, formatDisplayDate } from '@f0rge/ui'
import { ChevronRight } from 'lucide-react'
import type { RecentMeal } from '@/lib/api/types'
import { MealThumbnail } from './meal-thumbnail'
import styles from './meal-logging.module.css'

interface LogAgainRowProps {
  meal: RecentMeal
  onSelect: () => void
}

export function LogAgainRow({ meal, onSelect }: LogAgainRowProps) {
  return (
    <Button type="button" variant="ghost" className={styles.row} onClick={onSelect}>
      <MealThumbnail photoId={meal.source_photo_id} hasImage={meal.has_image !== false} iconKey={meal.icon_key} />
      <span className={styles.title}>
        <strong>{meal.dish_name}</strong>
        <small>
          {formatDisplayDate(meal.last_logged)}
          {meal.times_logged > 1 && `, logged ${meal.times_logged} times`}
        </small>
      </span>
      <ChevronRight aria-hidden className="size-4" />
    </Button>
  )
}
