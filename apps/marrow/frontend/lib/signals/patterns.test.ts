import { describe, expect, it } from 'vitest'
import { daysEnding, shift } from './calendar'
import { readEntry, type Journal, type DailySource } from './measurements'
import { observe, factors, outcomes } from './patterns'
import { checkPrediction, checks } from './predictions'
import { matchDays } from './matching'

const base: DailySource = {
  schema_version: 5,
  overall: null,
  stress: null,
  sleep_quality: null,
  bloating: null,
  flare: null,
  meals_complete: null,
  alcohol_units: null,
  caffeine_servings: null,
  hot_shower: false,
  sick: false,
  symptoms_json: null,
  photos: [],
  user_added_flags: [],
  photo_derived_flags: [],
}
const good = outcomes([]).find((o) => o.id === 'good')!
const onset = outcomes([]).find((o) => o.id === 'onset')!
const sleep = factors([], {}, good.id).find((f) => f.id === 'sleep')!
const stress = factors([], {}, good.id).find((f) => f.id === 'priorStress')!
const dates = daysEnding('2026-03-31', 28)
const journal: Journal = Object.fromEntries(
  dates.map((day, i) => [day, { sleep: i % 2 ? 4 : 1, overall: i % 2 ? 3 : 0, stress: 2 }]),
)

describe('Reading a diary', () => {
  it('aligns the old anchors without treating unknown or corrupt answers as low scores', () => {
    const legacy = readEntry({ ...base, schema_version: 3, overall: 3, stress: 1, sleep_quality: 2 })
    expect(legacy).toMatchObject({ overall: 4, stress: 0, sleep: 2, flare: undefined })
    const current = readEntry({
      ...base,
      overall: 5,
      stress: 3,
      sleep_quality: 0,
      caffeine_servings: 0,
      bloating: 0,
    })
    expect(current).toMatchObject({
      overall: 4,
      stress: 2,
      sleep: undefined,
      bloating: 0,
      coffee: 0,
      alcohol: undefined,
    })
    expect(readEntry({ ...base, overall: 6, bloating: -1 })).toMatchObject({
      overall: undefined,
      bloating: undefined,
    })
  })
  it('asks for confirmation before inferring meal exposure from automatic tags or a missing tag', () => {
    const factor = factors(
      [{ id: 1, key: 'dairy', label: 'Dairy', archived: false, sort_order: 0 }],
      {},
      'good',
    ).find((f) => f.id === 'tag-dairy')!
    const get = (patch: Partial<DailySource>) => factor.get(readEntry({ ...base, ...patch }))
    expect(get({})).toBeUndefined()
    expect(get({ photo_derived_flags: ['dairy'] })).toBeUndefined()
    expect(get({ photo_derived_flags: ['dairy'], meals_complete: false })).toBeUndefined()
    expect(get({ photo_derived_flags: ['dairy'], meals_complete: true })).toBe(true)
    expect(get({ user_added_flags: ['dairy'] })).toBe(true)
    expect(get({ meals_complete: true })).toBe(false)
  })
  it('keeps symptom absences distinct from an explicit zero', () => {
    const symptom = outcomes([
      {
        id: 1,
        key: 'pain',
        label: 'Pain',
        sort_order: 0,
        archived: false,
        first_used_at: null,
        last_used_at: null,
      },
    ]).find((o) => o.id === 'sym-pain')!
    expect(symptom.get({ symptoms: {} }, {})).toBeUndefined()
    expect(symptom.get({ symptoms: { pain: 0 } }, {})).toBe(false)
    expect(symptom.get({ symptoms: { pain: 5 } }, {})).toBe(true)
  })
})

describe('Calendar timing and small samples', () => {
  it('uses the previous night from the selected date and stress from the actual day before', () => {
    const [a, b, c] = daysEnding('2026-03-30', 3)
    const entries = { [a]: { stress: 4 }, [c]: { sleep: 4, overall: 4 } }
    expect(observe(entries, [c], good, sleep).yes.hits).toBe(1)
    expect(observe(entries, [c], good, stress).gaps).toEqual([{ day: c, before: b, why: 'earlier' }])
    expect(observe({ ...entries, [b]: { stress: 1 } }, [c], good, stress).no.hits).toBe(1)
  })
  it('only considers flare starts after a confirmed flare-free day', () => {
    const days = daysEnding('2026-05-01', 6)
    const states = [undefined, true, true, false, false, true]
    const entries = Object.fromEntries(days.map((day, i) => [day, { flare: states[i], sleep: 4 }]))
    const c = observe(entries, days, onset, sleep)
    expect(c.rows.map((o) => o.hit)).toEqual([false, true])
    expect(c.gaps.map((g) => g.why)).toEqual(['outcome', 'priorFlare', 'continuation', 'continuation'])
  })
  it('shows early counts but withholds predictive claims with one or very few examples', () => {
    const one = observe(journal, dates.slice(0, 1), good, sleep)
    expect(one.diff).toBeNull()
    expect(one.robust).toBe(false)
    const both = observe(journal, dates.slice(0, 2), good, sleep)
    expect(both.diff).toBe(1)
    expect(both.robust).toBe(false)
    expect(checks(both)).toMatchObject({ better: false, valid: false, gain: null })
  })
  it('pairs dates only once, within 14 days and with a similar previous day', () => {
    const entries: Journal = Object.fromEntries(
      dates.map((day, i) => [day, { sleep: i % 3 === 0 ? 4 : 0, stress: 1, overall: 2 }]),
    )
    const result = matchDays(observe(entries, dates, good, sleep), entries, sleep, good)
    expect(result.pairs.length).toBeGreaterThan(1)
    const used = result.pairs.flatMap((p) => [p.a.day, p.b.day])
    expect(new Set(used).size).toBe(used.length)
    expect(result.pairs.every((p) => p.a.weekend === p.b.weekend && p.distance <= 14)).toBe(true)
    expect(used).not.toContain(dates[0])
  })
})

describe('Rolling prediction check', () => {
  it('trains strictly before each test day and scores both models on exactly the same observations', () => {
    const { rows } = observe(journal, dates, good, sleep)
    const result = checkPrediction(rows)
    expect(result.predictions).toHaveLength(20)
    expect(result.predictions[0].day).toBe(shift(dates[0], 8))
    const changed = rows.map((r, i) => (i === 8 ? { ...r, hit: !r.hit } : r))
    const first = checkPrediction(changed).predictions[0]
    expect(first).toEqual({ ...result.predictions[0], hit: !result.predictions[0].hit })
    const later = checkPrediction(rows.slice(0, 14))
    expect(later.predictions).toEqual(result.predictions.slice(0, 6))
    expect(result.gain).toBeCloseTo(result.baseline! - result.model!)
  })
  it('requires variation and repeat evidence across test weeks', () => {
    const same = Object.fromEntries(dates.map((day) => [day, { overall: 3, sleep: 4 }]))
    expect(checks(observe(same, dates, good, sleep))).toMatchObject({ better: false, valid: false })
    const short = observe(journal, dates.slice(0, 14), good, sleep)
    expect(checks(short)).toMatchObject({ better: false, repeats: false })
    const repeated = checks(observe(journal, dates, good, sleep))
    expect(repeated).toMatchObject({ better: true, repeats: true, valid: true })
  })
})
