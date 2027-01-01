import type { Hypothesis, HypothesisCreate } from '@/lib/api/types'

export function slugFromTitle(title: string) {
  return title
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 63)
}

// The reference field can also contain user text. Only rebuild a known, local
// comparison URL. Never follow arbitrary supplied links or copy unknown params.
export function comparisonLink(reference: string | null) {
  if (!reference?.startsWith('/signals?')) return null
  const params = new URLSearchParams(reference.slice('/signals?'.length))
  const outcome = params.get('outcome')
  const factor = params.get('factor')
  if (params.get('tab') !== 'patterns' || !outcome || !factor || outcome.length > 200 || factor.length > 200)
    return null
  const window = params.get('window')
  const safe = new URLSearchParams({ tab: 'patterns', outcome, factor })
  if (window === '7' || window === '28' || window === '56') safe.set('window', window)
  return '/signals?' + safe.toString()
}

export function followQuestion(
  outcome: { id: string; name: string },
  factor: { id: string; name: string },
  size: number,
  questions: Hypothesis[],
) {
  const params = new URLSearchParams({
    tab: 'patterns',
    outcome: outcome.id,
    factor: factor.id,
    window: String(size),
  })
  const cite = '/signals?' + params.toString()
  const existing = questions.find((q) => comparisonLink(q.cite) === cite)
  const title = (outcome.name + ' and ' + factor.name.toLowerCase()).slice(0, 200)
  const base = slugFromTitle(title) || 'comparison'
  const names = new Set(questions.map((q) => q.slug))
  let slug = base
  for (let i = 2; names.has(slug); i++) slug = base.slice(0, 62 - String(i).length) + '-' + i
  const data: HypothesisCreate = {
    title,
    slug,
    cite,
    kill_test: 'Look for dates when the pattern goes the other way.',
    next_move: 'Review the next week separately.',
  }
  return { existing, data }
}
