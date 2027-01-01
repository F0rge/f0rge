'use client'

import { useEffect, useRef, useState } from 'react'
import Link from 'next/link'
import { ArrowLeft, ArrowUpRight, Plus } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { PageShell } from '@/components/layout/page-shell'
import { HypothesisCard } from '@/components/hypotheses/hypothesis-card'
import { HypothesisQuickAdd, statuses } from '@/components/hypotheses/hypothesis-quick-add'
import { NOf1Card } from '@/components/hypotheses/n-of-1-card'
import { useHypotheses } from '@/lib/api/hooks'
import type { Hypothesis } from '@/lib/api/types'
import './scoreboard.css'

export default function HypothesesPage() {
  const { data: rows = [], isPending, isError, refetch } = useHypotheses()
  const [draft, setDraft] = useState<Hypothesis | 'new' | null>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  const previous = useRef(draft)
  const initialJump = useRef(false)
  useEffect(() => {
    if (previous.current !== draft) {
      previous.current = draft
      window.scrollTo(0, 0)
      heading.current?.focus({ preventScroll: true })
      return
    }
    if (initialJump.current || isPending || isError) return
    initialJump.current = true
    const target = rows.find((row) => window.location.hash === '#question-' + row.id)
    if (target) {
      const node = document.getElementById('question-' + target.id)
      node?.scrollIntoView({ block: 'start' })
      node?.focus({ preventScroll: true })
    }
  }, [draft, isPending, isError, rows])
  return (
    <PageShell className="hypotheses-ink">
      <Link href="/settings" className="question-link">
        <ArrowLeft size={16} />
        Back to settings
      </Link>
      <div className="scoreboard-grid">
        <h1 tabIndex={-1} ref={heading}>
          Hypothesis scoreboard
        </h1>
        <div>
          {draft ? (
            <HypothesisQuickAdd
              original={draft === 'new' ? undefined : draft}
              rows={rows}
              close={() => setDraft(null)}
            />
          ) : isPending ? (
            <p role="status">Loading questions…</p>
          ) : isError ? (
            <FetchError message="Couldn’t load your questions." onRetry={() => void refetch()} />
          ) : (
            <>
              <section>
                <p>Follow a question in Signals or write your own. Keep track of what would change your mind.</p>
                <div className="question-actions">
                  <Button className="question-primary" onClick={() => setDraft('new')}>
                    <Plus size={16} />
                    New question
                  </Button>
                  <Link className="question-link" href="/signals">
                    Explore signals
                    <ArrowUpRight size={16} />
                  </Link>
                </div>
                {!rows.length && <p className="question-caption">You haven’t saved any questions yet.</p>}
              </section>
              {statuses.map(({ value, label }) => {
                const items = rows.filter((q) => q.status === value)
                return items.length ? (
                  <section key={value}>
                    <h2>{label}</h2>
                    {items.map((row) => (
                      <HypothesisCard key={row.id} hypothesis={row} open={() => setDraft(row)} />
                    ))}
                  </section>
                ) : null
              })}
              <NOf1Card />
            </>
          )}
        </div>
      </div>
    </PageShell>
  )
}
