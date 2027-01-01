'use client'

import Link from 'next/link'
import { useState } from 'react'
import { ArrowUpRight, ChevronDown } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { useInsightsTreatmentResponse } from '@/lib/api/hooks'
import type { TreatmentResponseRow } from '@/lib/api/types'
import { display } from '@/lib/signals/calendar'

const date = (day: string) => display(day, { day: 'numeric', month: 'short', year: 'numeric' })

function TreatmentBar({ row }: { row: TreatmentResponseRow }) {
  const phases = [
    { label: 'Before', mean: row.baseline_mean, count: row.baseline_n },
    { label: 'During', mean: row.during_mean, count: row.during_n },
    ...(row.end_date ? [{ label: 'After', mean: row.after_mean, count: row.after_n }] : []),
  ]
  const max = Math.max(1, ...phases.map((p) => p.mean ?? 0))
  const delta = row.delta_during_vs_baseline
  return (
    <article>
      <h3>{row.name}</h3>
      <p>
        {row.type} · {date(row.start_date)} – {row.end_date ? date(row.end_date) : 'ongoing'}
      </p>
      <dl>
        {phases.map(({ label, mean, count }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>
              <span className="ratio-rail" aria-hidden>
                <i style={{ width: (100 * (mean ?? 0)) / max + '%' }} />
              </span>
              <strong>{mean === null ? '—' : mean.toFixed(2)}</strong>
              <span>
                {count} {count === 1 ? 'day' : 'days'}
              </span>
            </dd>
          </div>
        ))}
      </dl>
      {delta !== null && (
        <p>
          Change from before to during treatment{' '}
          <strong>
            {delta > 0 ? '+' : ''}
            {delta.toFixed(2)}
          </strong>
        </p>
      )}
    </article>
  )
}

function TreatmentRows({ outcome }: { outcome: string }) {
  const { data, isPending, isError, refetch } = useInsightsTreatmentResponse(outcome)
  if (isPending) return <p role="status">Loading treatment history…</p>
  if (isError) return <FetchError message="Couldn’t load your treatment history." onRetry={() => void refetch()} />
  return (
    <>
      {data.rows.length ? (
        <>
          <p>
            Each row compares averages over the 30 days before treatment, the full treatment period and up to 30
            days afterward. This uses all treatment dates. Other changes can also affect the scores.
          </p>
          {data.rows.map((row) => (
            <TreatmentBar key={row.treatment_id} row={row} />
          ))}
        </>
      ) : (
        <p>A comparison needs five or more readings in the 30 days before a treatment starts.</p>
      )}
      <Link href="/treatments" className="soft-link">
        Review treatments
        <ArrowUpRight size={16} />
      </Link>
    </>
  )
}

export function TreatmentResponse({ outcome, label }: { outcome: string; label: string }) {
  const [open, setOpen] = useState(false)
  return (
    <section className="treatment-comparisons">
      <h2>
        <Button variant="ghost" className="action-row" aria-expanded={open} onClick={() => setOpen(!open)}>
          {label} around treatments
          <ChevronDown size={16} />
        </Button>
      </h2>
      {open && <TreatmentRows outcome={outcome} />}
    </section>
  )
}
