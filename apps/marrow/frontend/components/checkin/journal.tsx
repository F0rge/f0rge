'use client'

import { useEffect, useState } from 'react'
import Link from 'next/link'
import { useSearchParams, useRouter } from 'next/navigation'
import { FetchError, formatLocalDate } from '@f0rge/ui'
import { PageShell } from '@/components/layout/page-shell'
import { PhotoFocusOverlay } from '@/components/shared/food-analysis/photo-focus-overlay'
import { useEntry } from '@/lib/api/hooks'
import { validDay } from '@/lib/checkin/week'
import { CheckinBoard } from './checkin-board'
import { CheckinBoardSkeleton } from './checkin-board-skeleton'
import './journal.css'
import './date-panel.css'
import './week-view.css'

export function Journal({ date }: { date?: string }) {
  const [today, setToday] = useState(() => formatLocalDate(new Date()))
  useEffect(() => {
    const sync = () => setToday(formatLocalDate(new Date()))
    const interval = window.setInterval(sync, 60_000)
    document.addEventListener('visibilitychange', sync)
    return () => {
      clearInterval(interval)
      document.removeEventListener('visibilitychange', sync)
    }
  }, [])
  const day = date ?? today
  return (
    <PageShell className="daybook-page">
      {validDay(day, today) ? (
        <Day key={day} date={day} today={today} />
      ) : (
        <div className="space-y-6">
          <h1 className="page-heading">Choose a past day or today</h1>
          <Link className="underline" href="/checkin">
            Back to today
          </Link>
        </div>
      )}
    </PageShell>
  )
}

function Day({ date, today }: { date: string; today: string }) {
  const { data: entry, isLoading, isError, refetch } = useEntry(date)
  const params = useSearchParams()
  const router = useRouter()
  const [focus, setFocus] = useState<number | null>(null)
  if (isLoading) return <CheckinBoardSkeleton />
  if (isError && !entry)
    return <FetchError message="Couldn’t load this check-in." onRetry={() => void refetch()} />

  const photos = entry?.photos ?? []
  const selected = focus ?? Number(params.get('meal'))
  function close() {
    setFocus(null)
    if (params.has('meal')) {
      const next = new URLSearchParams(params)
      next.delete('meal')
      router.replace(window.location.pathname + (next.size ? '?' + next : ''), { scroll: false })
    }
  }
  return (
    <>
      {isError && <FetchError message="Couldn’t refresh this day." onRetry={() => void refetch()} />}
      <CheckinBoard date={date} today={today} existingEntry={entry ?? null} onOpenPhotoFocus={setFocus} />
      <PhotoFocusOverlay
        date={date}
        photoId={photos.some((p) => p.id === selected) ? selected : null}
        photos={photos}
        onClose={close}
        onSelectPhoto={setFocus}
      />
    </>
  )
}
