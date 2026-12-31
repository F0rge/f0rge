import { useMemo } from 'react'
import { Button } from '@f0rge/ui'
import { ArrowRight, ChevronRight } from 'lucide-react'
import { shortDay } from '@/lib/signals/calendar'
import { matchDays } from '@/lib/signals/matching'
import { checks } from '@/lib/signals/predictions'
import type { Journal } from '@/lib/signals/measurements'
import { observe, type Outcome, type Factor, type Group } from '@/lib/signals/patterns'
import { navigate, type Route } from '@/lib/signals/query'
import { FollowQuestion } from './follow-question'
import { ModelReadout } from './model-readout'
import { PatternEvidence } from './pattern-evidence'
import { SimilarDays } from './similar-days'

function Counts({
  group,
  label,
  active,
  show,
}: {
  group: Group
  label: string
  active: boolean
  show: () => void
}) {
  const n = group.items.length
  return (
    <Button className="count-line" variant="ghost" onClick={show} aria-expanded={active} disabled={!n}>
      <span>
        <span>{label}</span>
        <b>{n ? group.hits + ' of ' + n : 'No days'}</b>
        {n > 0 && <ChevronRight size={16} />}
      </span>
      <span className="ratio-rail" aria-hidden>
        <i style={{ width: (group.rate ?? 0) * 100 + '%' }} />
      </span>
    </Button>
  )
}

interface Props {
  route: Route
  entries: Journal
  days: string[]
  outcome: Outcome
  factor: Factor
}

export function PatternStory({ route, entries, days, outcome: o, factor: f }: Props) {
  const { params, end, size } = route
  const { c, matched, v } = useMemo(() => {
    const c = observe(entries, days, o, f)
    return { c, matched: matchDays(c, entries, f, o), v: checks(c) }
  }, [entries, days, o, f])
  const past = ['good', 'bad', 'onset', 'flare', 'sick'].includes(o.id) ? ' were ' : ' was '
  const followup =
    f.id === 'shower'
      ? 'a hot shower'
      : f.id === 'duration'
        ? 'at least 7 hours of sleep'
        : f.id.startsWith('tag-')
          ? 'days tagged ' + f.name
          : f.yes.toLowerCase()
  const filter = params.get('dates')
  const show = (mode: string) => navigate({ dates: mode === filter ? null : mode, list: null }, true)
  const title = !c.rows.length
    ? 'No paired days yet'
    : c.diff === null
      ? 'Only one side is logged'
      : c.diff === 0
        ? 'The two rates match'
        : !c.robust || v.low < 3
          ? 'An early comparison'
          : o.name + past + (c.diff > 0 ? 'more common' : 'less common') + ' after ' + followup
  const openDay = (day: string) => navigate({ tab: 'day', date: day, until: end, dates: null, list: null })
  return (
    <div className="pattern-layout">
      <div className="pattern-story">
        <div className="pattern-kicker">
          <span>{f.lag ? 'The day before' : 'The night before'}</span>
          <span>
            {c.rows.length} of {days.length} days compared
          </span>
        </div>
        <h2 aria-live="polite">{title}</h2>
        <p className="definition">{o.rule}</p>
        <div className="count-chart">
          <Counts group={c.yes} label={f.yes} active={filter === 'yes'} show={() => show('yes')} />
          <Counts group={c.no} label={f.no} active={filter === 'no'} show={() => show('no')} />
        </div>
        <p className="pattern-caution">
          {!c.rows.length && !f.lag && f.id === 'sleep' && ['good', 'bad'].includes(o.id)
            ? 'Rate your day and last night’s sleep together. The first pair will appear here right away.'
            : c.diff === null
              ? 'Both groups need an entry before there’s a difference to compare.'
              : c.diff === 0
                ? 'There is no observed difference in this period.'
                : !c.robust
                  ? 'Leaving out just one day can erase or reverse this difference.'
                  : 'The difference holds when any one day is left out. Other factors could still explain it.'}
        </p>
        <PatternEvidence
          {...{ c, filter, show, openDay }}
          expanded={params.get('list') === 'all'}
          outcome={o}
          factor={f}
          exceptions={v.exceptions}
        />
        <SimilarDays {...{ matched, openDay }} outcome={o} factor={f} />
        <details className="pattern-rules">
          <summary>How the days are counted</summary>
          <p>{f.rule}</p>
          <p>
            Only answered pairs count. Days in a row may reflect the same episode. These comparisons cannot
            establish a cause.
          </p>
          <p>
            The first group covers {c.yes.runs} {c.yes.runs === 1 ? 'stretch' : 'stretches'} of days and the second
            covers {c.no.runs}.
          </p>
        </details>
        <div className="pattern-actions">
          <FollowQuestion outcome={o} factor={f} size={size} />
          <Button className="soft-link" variant="ghost" onClick={() => openDay(end)}>
            Review {shortDay(end)}
            <ArrowRight size={15} />
          </Button>
        </div>
      </div>
      <ModelReadout openDay={openDay} outcome={o} factor={f} comparison={c} tests={v} />
    </div>
  )
}
