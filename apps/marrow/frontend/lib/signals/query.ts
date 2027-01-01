import { valid } from './calendar'
import { isMetric } from './measurements'

type Params = Pick<URLSearchParams, 'get' | 'has'>
export type Change = Record<string, string | null>
export type Navigate = (patch: Change, replace?: boolean) => void
export type Route = ReturnType<typeof signalRoute>

const modelMeasures = ['overall', 'bloating', 'sleep_quality', 'stress', 'sick']

export function signalRoute(params: Params, today: string) {
  const tab = params.get('tab')
  const outcome = params.get('outcome')
  const legacyOutcome = !!outcome && (modelMeasures.includes(outcome) || outcome.startsWith('sym_'))
  const oldTrend =
    tab === 'trends' &&
    (params.has('start') ||
      (legacyOutcome && !params.has('factor') && !params.has('metric') && !params.has('span')))
  const advanced =
    tab === 'today' || tab === 'drivers' || oldTrend || (!tab && (params.has('start') || legacyOutcome))
  const view = advanced
    ? 'advanced'
    : tab === 'day'
      ? 'day'
      : tab === 'trends' || (!tab && (params.has('with') || params.has('span') || params.has('end')))
        ? 'trends'
        : 'patterns'
  const requested = params.get('date'),
    trendEnd = params.get('end'),
    until = params.get('until')
  const date = valid(requested, today) ? requested : today
  const end =
    view === 'trends' && valid(trendEnd, today)
      ? trendEnd
      : view === 'patterns' && valid(until, today)
        ? until
        : date
  const span = params.get('span')
  const windowSize = params.get('window')
  const size =
    view === 'trends'
      ? span === '28'
        ? 28
        : span === '14'
          ? 14
          : 7
      : view === 'day'
        ? 29
        : windowSize === '7'
          ? 7
          : windowSize === '56'
            ? 56
            : 28
  const asked = params.get('metric'),
    paired = params.get('with')
  const metric = isMetric(asked) ? asked : 'overall'
  const compare = isMetric(paired) && metric !== paired ? paired : null
  return { view, date, end, size, today, metric, compare, outcome, factor: params.get('factor'), params }
}

export const navigate: Navigate = (patch, replace = false) => {
  const params = new URLSearchParams(window.location.search)
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) params.delete(key)
    else params.set(key, value)
  }
  const url = '/signals?' + params.toString()
  if (replace) window.history.replaceState(null, '', url)
  else window.history.pushState(null, '', url)
}
