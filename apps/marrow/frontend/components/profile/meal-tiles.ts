import { formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { mealClock, savedMealTime } from '@/components/checkin/meal-draft'
import type { Photo } from '@/lib/api/types'

/** One cover per saved dish. Older photos without a meal ID remain individually visible. */
export function mealCovers(photos: Photo[]) {
  const seen = new Set<number>()
  return photos.filter(({ meal_id: id }) => {
    if (id == null) return true
    if (seen.has(id)) return false
    seen.add(id)
    return true
  })
}

/** Use the editor's UTC interpretation for both the local calendar day and clock. */
export function mealStamp(photo: Pick<Photo, 'meal_time' | 'created_at'>): string {
  const date = savedMealTime(photo.meal_time) ?? savedMealTime(photo.created_at)
  return date ? `${formatDisplayDate(formatLocalDate(date))} ${mealClock(date)}` : ''
}
