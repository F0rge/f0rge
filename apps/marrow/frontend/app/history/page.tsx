'use client'

import { Suspense } from 'react'
import { useSearchParams } from 'next/navigation'
import { CalendarDays } from 'lucide-react'
import { Button, FetchError, formatLocalDate } from '@f0rge/ui'
import { CalendarView } from '@/components/history/calendar-view'
import { EntrySummary } from '@/components/history/entry-summary'
import { EntryCard } from '@/components/history/entry-card'
import { ProtocolStreakHint } from '@/components/history/protocol-streak-hint'
import { historyDate } from '@/components/history/calendar-date'
import { PageShell } from '@/components/layout/page-shell'
import { useEntries } from '@/lib/api/hooks'
import HistoryLoading from './loading'
import '@/components/history/history.css'

function HistoryContent() {
  const params = useSearchParams()
  const today = formatLocalDate(new Date())
  const date = historyDate(params.get('date'), params.get('month'), today)
  const month = date.slice(0, 7)
  const { data: entries = [], isLoading, isError, refetch } = useEntries(month)

  function select(next: string) {
    const query = new URLSearchParams(params)
    query.set('date', next)
    query.set('month', next.slice(0, 7))
    window.history.replaceState(null, '', '/history?' + query)
  }

  return (
    <PageShell className="history-page">
      <div className="history-heading">
        <h1>History</h1>
        {date !== today && <Button variant="outline" onClick={() => select(today)}>
          <CalendarDays size={16} />Go to today
        </Button>}
      </div>
      <div className="history-panes">
        <div className="min-w-0">
          <CalendarView today={today} selected={date} select={select} recorded={new Set(entries.map(e => e.date))} />
          <ProtocolStreakHint month={month} />
          {entries.length > 0 && (
            <details className="history-recent">
              <summary>Recent entries</summary>
              <div className="max-h-80 overflow-y-auto">
                {[...entries].sort((a, b) => b.date.localeCompare(a.date)).map(entry => (
                  <EntryCard key={entry.id} entry={entry} onClick={() => select(entry.date)} />
                ))}
              </div>
            </details>
          )}
        </div>
        {isError ? <FetchError message="Failed to load history." onRetry={() => refetch()} />
          : isLoading ? <div role="status" aria-label="Loading entries" className="h-52 rounded-2xl bg-muted motion-safe:animate-pulse" />
            : <EntrySummary date={date} entry={entries.find(e => e.date === date)} />}
      </div>
    </PageShell>
  )
}

export default function HistoryPage() {
  return <Suspense fallback={<HistoryLoading />}><HistoryContent /></Suspense>
}
