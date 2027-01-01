'use client'

import { useEffect, useRef } from 'react'
import Link from 'next/link'
import { useSearchParams } from 'next/navigation'
import { Button, formatLocalDate } from '@f0rge/ui'
import { ArrowRight, ArrowLeft, ArrowUpRight } from 'lucide-react'
import { PinnedMarkers, usePinnedMarkers } from '@/components/labs/pinned-markers'
import { navigate, signalRoute, type Route } from '@/lib/signals/query'
import { Advanced } from './advanced'
import { SignalJournal } from './signal-journal'

const choices = [
  ['patterns', 'Patterns'],
  ['day', 'One day'],
  ['trends', 'Trends'],
] as const

function focusPins() {
  const heading = document.getElementById('pinned-markers')
  heading?.scrollIntoView({ block: 'start' })
  heading?.focus({ preventScroll: true })
}

function PinnedJump({ route }: { route: Route }) {
  const { pinned } = usePinnedMarkers()
  const jump = route.view === 'trends' && route.params.get('pinned') === 'yes'
  useEffect(() => {
    if (!jump || !pinned.length) return
    const frame = requestAnimationFrame(focusPins)
    return () => cancelAnimationFrame(frame)
  }, [jump, pinned.length])
  if (!pinned.length) return null
  return (
    <Button
      className="soft-link pin-jump"
      variant="ghost"
      onClick={() =>
        jump ? focusPins() : navigate({ tab: 'trends', metric: route.metric, pinned: 'yes', start: null })
      }
    >
      Pinned lab markers ({pinned.length})<ArrowRight size={15} />
    </Button>
  )
}

export function SignalsHome() {
  const params = useSearchParams()
  const route = signalRoute(params, formatLocalDate(new Date()))
  const advanced = route.view === 'advanced'
  const last = useRef(route.view)
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (last.current === route.view) return
    last.current = route.view
    window.scrollTo(0, 0)
    heading.current?.focus({ preventScroll: true })
  }, [route.view])
  return (
    <div className="signals-ink">
      <div className="insight-title" data-tour="signals-header">
        <h1 ref={heading} tabIndex={-1}>
          Signals
        </h1>
        {advanced ? (
          <Link href="/signals" className="soft-link">
            <ArrowLeft size={16} />
            Back to patterns
          </Link>
        ) : (
          <div className="interval" role="group" aria-label="Signals view">
            {choices.map(([id, text]) => (
              <Button
                key={id}
                variant="ghost"
                aria-pressed={route.view === id}
                onClick={() =>
                  navigate({
                    tab: id,
                    metric: route.metric,
                    dates: null,
                    detail: null,
                    list: null,
                    pinned: null,
                    start: null,
                  })
                }
              >
                {text}
              </Button>
            ))}
          </div>
        )}
      </div>
      {advanced ? (
        <Advanced route={route} />
      ) : (
        <>
          <PinnedJump route={route} />
          <SignalJournal route={route} />
          {route.view === 'trends' && <PinnedMarkers />}
          <nav className="signal-links" aria-label="More analysis">
            <Link className="soft-link" href="/signals?tab=today">
              Advanced analysis
              <ArrowUpRight size={16} />
            </Link>
            <Link className="soft-link" href="/hypotheses">
              Saved questions
              <ArrowRight size={16} />
            </Link>
          </nav>
        </>
      )}
    </div>
  )
}
