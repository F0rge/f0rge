import { describe, expect, it } from 'vitest'
import { historyDate, keyTarget, shiftMonth } from './calendar-date'

const today = '2026-03-26'
describe('History calendar', () => {
  it('accepts links from Today and older month bookmarks', () => {
    expect(historyDate('2025-11-03', '2025-12', today)).toBe('2025-11-03')
    expect(historyDate(null, '2024-02', today)).toBe('2024-02-29')
    expect(historyDate(null, '2026-03', today)).toBe(today)
  })
  it('rejects invalid and future dates before fetching', () => {
    expect(historyDate('2026-02-29', null, today)).toBe(today)
    expect(historyDate('2027-01-03', null, today)).toBe(today)
    expect(historyDate(null, 'hello', today)).toBe(today)
  })
  it('preserves local dates, clamping to the end of the month or today', () => {
    expect(shiftMonth('2025-03-31', -1, today)).toBe('2025-02-28')
    expect(shiftMonth('2025-12-31', 1, today)).toBe('2026-01-31')
    expect(shiftMonth('2026-02-28', 1, today)).toBe(today)
    expect(keyTarget('ArrowDown', '2025-03-27', today)).toBe('2025-04-03')
    expect(keyTarget('Home', '2025-12-31', today)).toBe('2025-12-29')
    expect(keyTarget('End', '2025-12-31', today)).toBe('2026-01-04')
    expect(keyTarget('ArrowRight', today, today)).toBe(today)
    expect(keyTarget('Enter', today, today)).toBeNull()
  })
})
