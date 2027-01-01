import { expect, describe, it } from 'vitest'
import { comparisonLink, measurementSummary, reviewHealthFile } from './health-review'

describe('health import review', () => {
  it('previews the same per-day updates as the import endpoint, including zero values', () => {
    const data = [
      { date: '2026-02-28', steps: 2, sleep_hours: 8 },
      { date: '2026-03-01', resting_hr: 61 },
      { date: '2026-02-28', steps: 0 },
    ]
    const result = reviewHealthFile(JSON.stringify(data), 'measurements.JSON')
    expect(result).toEqual({ ok: true, samples: [
      { date: '2026-03-01', resting_hr: 61, source: 'manual_import' },
      { date: '2026-02-28', sleep_hours: 8, steps: 0, source: 'manual_import' },
    ] })
    expect(measurementSummary(data[2])).toContain('0 steps')
  })

  it('rejects invalid calendar dates before transmitting anything', () => {
    expect(reviewHealthFile('date,steps\n2026-02-29,30', 'steps.csv').ok).toBe(false)
    expect(reviewHealthFile('date,steps\n2024-02-29,30', 'steps.csv').ok).toBe(true)
  })

  it('pairs last night’s sleep with today and activity with the following day', () => {
    const date = '2026-12-31'
    expect(comparisonLink([{ date, sleep_hours: 8 }], date)).toContain('factor=duration&until=2026-12-31')
    expect(comparisonLink([{ date, steps: 10 }], date)).toBeUndefined()
    expect(comparisonLink([{ date, steps: 10 }], '2027-01-01')).toContain('factor=steps&until=2027-01-01')
  })
})
