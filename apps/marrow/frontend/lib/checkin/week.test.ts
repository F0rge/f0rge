import { describe, expect, it } from 'vitest'
import { moveDay, reading, validDay, weekDays, weekEnding, type DayScores } from './week'

const scores: DayScores = { overall: 3, sleep_quality: null, stress: 5, bloating: 0, schema_version: 5 }

describe('Daybook week', () => {
  it('uses the same height for legacy and current midpoints without changing recorded labels', () => {
    expect(reading(scores, 'overall')).toEqual({ label: 'OK', fraction: 0.5 })
    expect(reading({ ...scores, schema_version: 3, overall: 2 }, 'overall')).toEqual({
      label: 'Standard',
      fraction: 0.5,
    })
    expect(reading({ ...scores, schema_version: 3, overall: 3 }, 'overall')?.fraction).toBe(1)
  })
  it('keeps an unanswered day separate from the lowest rating', () => {
    expect(reading(undefined, 'stress')).toBeNull()
    expect(reading(scores, 'sleep')).toBeNull()
    expect(reading(scores, 'bloating')).toEqual({ label: 'None', fraction: 0 })
    expect(reading(scores, 'stress')).toEqual({ label: 'Severe', fraction: 1 })
  })
  it('preserves selected weeks and rolls across local month, year and clock boundaries', () => {
    expect(weekDays('2027-01-03')[0]).toBe('2026-12-28')
    expect(weekEnding('2026-12-22', '2026-12-24', '2026-12-31')).toBe('2026-12-24')
    expect(weekEnding('2026-12-22', '2026-12-31', '2026-12-31')).toBe('2026-12-22')
    expect(moveDay('2026-03-29', 1)).toBe('2026-03-30')
    expect(validDay('2026-02-29', '2026-12-31')).toBe(false)
    expect(validDay('2027-01-01', '2026-12-31')).toBe(false)
  })
})
