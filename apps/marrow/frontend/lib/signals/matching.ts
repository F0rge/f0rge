import type { Comparison, Observation, Factor, Outcome } from './patterns'
import type { Journal } from './measurements'
import { shift } from './calendar'

// An exploratory within-person comparison. Pair selection never uses the two
// current outcomes. Earlier days use the same timing rules as the main contrast.
export function matchDays(c: Comparison, entries: Journal, f: Factor, o: Outcome) {
  const pool: { a: Observation; b: Observation; distance: number }[] = []
  const context = (r: Observation) => {
    const yesterday = entries[shift(r.day, -1)] || {}
    const level = yesterday.overall
    const stress = yesterday.stress
    if (level === undefined || (o.id !== 'onset' && r.prior === undefined)) return null
    if (f.id !== 'priorStress' && stress === undefined) return null
    return [
      r.weekend,
      level <= 1 ? 0 : level >= 3 ? 2 : 1,
      f.id === 'priorStress' || (stress ?? 0) >= 3,
      o.id === 'onset' || r.prior,
    ].join('/')
  }
  for (const a of c.yes.items) {
    const key = context(a)
    if (key === null) continue
    for (const b of c.no.items) {
      const distance = Math.abs(a.position - b.position)
      if (distance <= 14 && key === context(b)) pool.push({ a, b, distance })
    }
  }
  pool.sort((x, y) => x.distance - y.distance || x.a.position - y.a.position || x.b.position - y.b.position)
  const used = new Set<string>()
  const pairs = pool.filter(({ a, b }) => {
    if (used.has(a.day) || used.has(b.day)) return false
    used.add(a.day)
    used.add(b.day)
    return true
  })
  const yes = pairs.filter((p) => p.a.hit).length,
    no = pairs.filter((p) => p.b.hit).length
  const tied = pairs.filter((p) => p.a.hit === p.b.hit).length
  return { pairs, yes, no, tied }
}
