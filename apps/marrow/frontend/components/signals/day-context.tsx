import { Button, FetchError } from '@f0rge/ui'
import { ChevronRight } from 'lucide-react'
import Link from 'next/link'
import { useEntryTrackerValues, useTrackers } from '@/lib/api/hooks'
import { observe, type Factor, type Outcome } from '@/lib/signals/patterns'
import { labelFor, type Journal, type Reading } from '@/lib/signals/measurements'
import { shift } from '@/lib/signals/calendar'
import { navigate } from '@/lib/signals/query'
import { useReviewHref } from './review-link'

function phrase(label: string) {
  return label.toLowerCase().replace(/\bok\b/g, 'OK')
}

function factorValue(f: Factor, e: Reading) {
  const seen = f.get(e)
  if (seen === undefined) return 'Not recorded'
  switch (f.id) {
    case 'sleep':
      return labelFor(e, 'sleep')
    case 'priorStress':
      return labelFor(e, 'stress')
    case 'coffee':
      return e.coffee + (e.coffee === 1 ? ' serving' : ' servings')
    case 'alcohol':
      return e.alcohol + (e.alcohol === 1 ? ' unit' : ' units')
    case 'duration':
      return e.duration + ' hours'
    case 'steps':
      return e.steps?.toLocaleString('en-GB') + ' steps'
    default:
      return seen ? f.yes : f.no
  }
}

interface EarlierProps {
  factor: Factor
  outcome?: Outcome
  days: string[]
  date: string
  entries: Journal
}
export function Earlier({ factor: f, outcome: o, days, date, entries }: EarlierProps) {
  const previous = shift(date, -1),
    source = f.lag ? previous : date
  const e = entries[source] ?? {}
  const seen = f.get(e)
  const c = o && observe(entries, days, o, f)
  const paired = c && (seen ? c.yes : c.no)
  const other = c && (seen ? c.no : c.yes)
  const unusual = days.map((d) => f.get(entries[shift(d, -f.lag)] ?? {})).filter((v) => v !== undefined)
  const n = unusual.filter((v) => v === seen).length
  const uncommon = unusual.length >= 5 && n * 3 <= unusual.length
  const metric = f.id === 'priorStress' ? 'stress' : f.id
  const { href, hidden } = useReviewHref(f.section, source, metric)
  const ready = o && paired && other && paired.items.length > 0 && other.items.length > 0
  const missing = seen === undefined
  const hint = hidden
    ? 'Show section in Settings'
    : !f.section
      ? 'Review imported data'
      : f.section === 'food'
        ? 'Review the meal log'
        : 'Review this entry'
  const content = (
    <>
      <span>
        <span className="earlier-label">
          <strong>{f.name}</strong>
          <span>{factorValue(f, e)}</span>
        </span>
        {uncommon && !missing && (
          <small>
            Recorded on {n} of {unusual.length} earlier days.
          </small>
        )}
        {missing ? (
          <small>{hint}</small>
        ) : ready ? (
          <small>
            {o.name} after {seen ? phrase(f.yes) : phrase(f.no)}{' '}
            <b>
              {paired.hits} of {paired.items.length}
            </b>
            <br />
            After {seen ? phrase(f.no) : phrase(f.yes)}{' '}
            <b>
              {other.hits} of {other.items.length}
            </b>
          </small>
        ) : o ? (
          <small>View available dates</small>
        ) : null}
      </span>
      <ChevronRight size={17} />
    </>
  )
  if (missing || !o)
    return (
      <Link prefetch={false} className="earlier-row" href={href}>
        {content}
      </Link>
    )
  return (
    <Button
      className="earlier-row"
      variant="ghost"
      onClick={() =>
        navigate({ tab: 'patterns', factor: f.id, outcome: o.id, until: previous, window: '28', dates: null })
      }
    >
      {content}
    </Button>
  )
}

// Custom logs currently have a date endpoint only. Keep the actual prior
// answers visible without requesting an entire month one day at a time.
export function TrackerContext({ date }: { date: string }) {
  const trackers = useTrackers()
  const list = trackers.data?.filter((t) => !t.is_seed && !t.archived) ?? []
  const values = useEntryTrackerValues(list.length ? date : '')
  const { href } = useReviewHref('trackers', date)
  const failure = trackers.isError ? trackers : values.isError ? values : null
  if (failure) return <FetchError message="Couldn’t load custom trackers." onRetry={() => void failure.refetch()} />
  if (!list.length || !values.data) return null
  return (
    <>
      {list.map((t) => {
        const value = values.data.find((v) => v.tracker_id === t.id)?.value
        if (value === undefined) return null
        return (
          <Link key={t.id} prefetch={false} className="earlier-row" href={href}>
            <span>
              <span className="earlier-label">
                <strong>{t.name}</strong>
                <span>{t.kind === 'binary' ? (value ? 'Yes' : 'No') : value + ' ' + (t.unit ?? '')}</span>
              </span>
            </span>
            <ChevronRight size={17} />
          </Link>
        )
      })}
    </>
  )
}
