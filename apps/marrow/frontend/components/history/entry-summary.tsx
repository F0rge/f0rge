import type { Entry } from '@/lib/api/types'
import { mealsInTimeOrder } from '@/components/checkin/meal-draft'
import { localDay } from './calendar-date'
import { EntryRows } from './entry-rows'
import { MealSummary } from './meal-summary'

export function DayTitle({ date }: { date: string }) {
  const day = localDay(date)
  return <>
    {day.toLocaleDateString('en-GB', { weekday: 'long' })}<br />
    {day.toLocaleDateString('en-GB', { day: 'numeric', month: 'long' })}
  </>
}

export function EntrySummary({ date, entry }: { date: string; entry?: Entry }) {
  return (
    <section className="history-summary" aria-label="Entry summary">
      <h2 aria-live="polite"><DayTitle date={date} /></h2>
      {entry && mealsInTimeOrder(entry.photos).map(photo => (
        <MealSummary key={photo.id} date={date} photo={photo} />
      ))}
      <EntryRows date={date} entry={entry} />
    </section>
  )
}
