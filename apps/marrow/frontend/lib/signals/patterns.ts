import { asDate, shift } from './calendar'
import type { Journal, Reading } from './measurements'
import type { CardId } from '@/lib/checkin/card-order'
export { outcomes } from './outcomes'
export { factors } from './factors'

interface Measure {
  id: string
  name: string
  rule: string
  section: CardId | null
}
export interface Outcome extends Measure {
  singular: string
  get: (e: Reading, previous: Reading) => boolean | undefined
}
export interface Factor extends Measure {
  yes: string
  no: string
  lag: 0 | 1
  get: (entry: Reading) => boolean | undefined
}

export type Observation = {
  day: string
  before: string
  hit: boolean
  exposed: boolean
  prior: boolean | undefined
  weekend: boolean
  position: number
}
export type Missing = { day: string; before: string; why: 'earlier' | 'outcome' | 'priorFlare' | 'continuation' }
export type Group = { items: Observation[]; hits: number; rate: number | null; runs: number }
function group(items: Observation[]): Group {
  const hits = items.filter((o) => o.hit).length
  const runs = items.filter((o, i) => i === 0 || shift(o.day, -1) !== items[i - 1].day).length
  return { items, hits, rate: items.length ? hits / items.length : null, runs }
}
function withoutOne(g: Group, r: Observation) {
  return (g.hits - Number(r.hit)) / (g.items.length - 1)
}
export function observe(entries: Journal, days: string[], outcome: Outcome, factor: Factor) {
  const rows: Observation[] = [],
    gaps: Missing[] = []
  days.forEach((day, position) => {
    const earlier = shift(day, -1)
    const previous = entries[earlier] || {}
    const before = factor.lag === 1 ? earlier : day
    const e = entries[day] || {}
    const hit = outcome.get(e, previous)
    const exposed = factor.get(entries[before] || {})
    if (outcome.id === 'onset' && e.flare !== undefined && previous.flare !== false) {
      gaps.push({ day, before: earlier, why: previous.flare ? 'continuation' : 'priorFlare' })
      return
    }
    if (hit === undefined || exposed === undefined) {
      gaps.push({ day, before, why: hit === undefined ? 'outcome' : 'earlier' })
      return
    }
    const prior = outcome.get(previous, entries[shift(day, -2)] || {})
    rows.push({ day, before, hit, exposed, prior, weekend: [0, 6].includes(asDate(day).getDay()), position })
  })
  const yes = group(rows.filter((r) => r.exposed)),
    no = group(rows.filter((r) => !r.exposed))
  const diff = yes.rate === null || no.rate === null ? null : yes.rate - no.rate
  const changes = rows.filter((o, i) => i > 0 && o.exposed !== rows[i - 1].exposed).length
  const robust =
    diff !== null &&
    diff !== 0 &&
    yes.items.length > 1 &&
    no.items.length > 1 &&
    rows.every((r) => {
      const a = r.exposed ? withoutOne(yes, r) : yes.rate
      const b = r.exposed ? no.rate : withoutOne(no, r)
      return a !== null && b !== null && Math.sign(a - b) === Math.sign(diff)
    })
  return { rows, gaps, yes, no, diff, changes, robust }
}
export type Comparison = ReturnType<typeof observe>
