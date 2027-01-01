'use client'

import { Fragment } from 'react'
import Link from 'next/link'
import { ArrowUpRight, Check } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { useProtocol } from '@/lib/api/hooks'
import type { Entry } from '@/lib/api/types'
import { ProtocolCard } from './cards'
import { buildCheckinCardRenderers } from './checkin-card-registry'
import { useCheckinBoardState } from './use-checkin-board-state'
import { JournalHeader } from './journal-header'
import { useWeek } from './use-week'
import { DatePanel } from './date-panel'
import { WeekView } from './week-view'

interface CheckinBoardProps {
  date: string
  today: string
  existingEntry: Entry | null
  onOpenPhotoFocus: (photoId: number) => void
}

export function CheckinBoard({ date, today, existingEntry, onOpenPhotoFocus }: CheckinBoardProps) {
  const state = useCheckinBoardState(date, existingEntry)
  const { visible } = state
  const render = buildCheckinCardRenderers({ date, existingEntry, state, onOpenPhotoFocus })
  const week = useWeek(date, today, state.scores)
  const { data: protocol } = useProtocol(date)
  const hasProtocol = !!protocol?.items.length
  const plan = hasProtocol && (
    <section id="section-protocol" className="entry-part">
      <ProtocolCard
        date={date}
        collapsed={state.isCardCollapsed('protocol')}
        onToggleCollapsed={() => state.toggleCardCollapsed('protocol')}
      />
    </section>
  )
  const defaults = state.seeded && (
    <div className="defaults-notice">
      <p>Starting with your defaults</p>
      <Button variant="ghost" onClick={state.keepDefaults}>
        Keep defaults
      </Button>
      <Button variant="ghost" onClick={state.startBlank}>
        Start blank
      </Button>
    </div>
  )
  if (week.expanded) return <WeekView defaults={defaults} week={week} state={state} render={render} />
  return (
    <div className="journal-layout">
      <DatePanel week={week} />
      <div className="journal-entry">
        <JournalHeader date={date} state={state} hasProtocol={hasProtocol} />
        {defaults}
        {!visible.includes('wellbeing') && plan}
        {visible.length === 0 && (
          <div className="py-10" data-tour="checkin-empty-sections">
            <h2 className="mb-5 text-xl">All sections are hidden</h2>
            <Link href="/customize/reorder" className="journal-primary">
              Choose sections
            </Link>
          </div>
        )}
        {visible.map((id) => (
          <Fragment key={id}>
            <section id={'section-' + id} className="entry-part" data-tour={'checkin-' + id}>
              {render[id]()}
            </section>
            {id === 'wellbeing' && plan}
          </Fragment>
        ))}
        <div className="journal-end">
          <Link href={'/signals?tab=day&date=' + date}>
            View signals
            <ArrowUpRight size={16} />
          </Link>
          <Link className="journal-primary" href={'/history/' + date}>
            <Check size={17} />
            Review entry
          </Link>
        </div>
      </div>
    </div>
  )
}
