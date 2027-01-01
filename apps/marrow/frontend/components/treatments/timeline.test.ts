import { describe, expect, it } from 'vitest'
import { daysBetween, shiftDate, timelineBar, timelineRange, treatmentView } from './timeline'

const today = '2026-03-30'
const first = '2026-03-21'
const course = { start_date: '2026-03-29', end_date: null }
describe('Treatment timeline', () => {
  it('uses inclusive calendar days across daylight saving', () => {
    expect(daysBetween('2026-03-29', today)).toBe(1)
    expect(shiftDate('2026-03-29', 1)).toBe(today)
    expect(timelineBar(course, first, today, today)).toEqual({ left: 80, width: 20 })
  })
  it('includes a single day and clamps to the active range', () => {
    expect(timelineBar(course, today, today, today)).toEqual({ left: 0, width: 100 })
    expect(timelineBar(course, first, '2026-03-28', today)).toBeNull()
  })
  it('allows the previous 90-day window alongside the full timeline', () => {
    expect(timelineRange([course], today, null)).toEqual({ first: course.start_date, last: today, zoom: false })
    expect(timelineRange([course], today, '2026-01-01').last).toEqual('2026-03-31')
    expect(timelineRange([course], today, '2026-02-31').zoom).toBe(false)
  })
  it('separates stopped courses from planned ends', () => {
    expect(treatmentView(course, today)).toBe('current')
    expect(treatmentView({ ...course, end_date: today }, today)).toBe('past')
    expect(treatmentView({ ...course, end_date: '2026-04-04' }, today)).toBe('current')
  })
})
