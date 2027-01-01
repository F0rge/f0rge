'use client'

import { use } from 'react'
import Link from 'next/link'
import { ArrowLeft, CalendarDays } from 'lucide-react'
import { FetchError, formatLocalDate } from '@f0rge/ui'
import { useEntry } from '@/lib/api/hooks'
import { PageShell } from '@/components/layout/page-shell'
import { DayTitle } from '@/components/history/entry-summary'
import { EntryRows } from '@/components/history/entry-rows'
import { mealsInTimeOrder, savedMealTime } from '@/components/checkin/meal-draft'
import { MealSummary } from '@/components/history/meal-summary'
import { validDay } from '@/components/history/calendar-date'
import '@/components/history/history.css'

export default function HistoryDatePage({ params }: { params: Promise<{ date: string }> }) {
  const { date } = use(params)
  const valid = validDay(date) && date <= formatLocalDate(new Date())
  const { data: entry, isLoading, isError, refetch } = useEntry(valid ? date : '')
  if (!valid) return (
    <PageShell><h1>Date unavailable</h1><Link className="underline" href="/history">View history</Link></PageShell>
  )

  return (
    <PageShell className="history-page">
      <div className="history-review">
        <Link className="inline-flex min-h-11 items-center gap-2 text-sm text-muted-foreground" href={'/checkin/' + date}>
          <ArrowLeft size={17} />Back to check-in
        </Link>
        <div className="history-frame">
          <h1><DayTitle date={date} /><span className="sr-only"> {date.slice(0, 4)}</span></h1>
          <div className="grid min-w-0">
            {isError ? <FetchError message="Failed to load this entry." onRetry={() => refetch()} />
              : isLoading ? <div role="status" aria-label="Loading entry" className="h-56 rounded-2xl bg-muted motion-safe:animate-pulse" />
                : <>
                  {entry && mealsInTimeOrder(entry.photos).map(photo => <MealSummary key={photo.id} date={date} photo={photo} review />)}
                  <EntryRows date={date} entry={entry} review />
                  {entry?.entry_time && <p className="pt-4 text-sm text-muted-foreground">
                    Last logged at {savedMealTime(entry.entry_time)?.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}
                    {entry.period_of_day && ' (' + entry.period_of_day + ')'}
                  </p>}
                </>}
            <Link className="history-action" href={'/history?date=' + date}><CalendarDays size={17} />View history</Link>
          </div>
        </div>
      </div>
    </PageShell>
  )
}
