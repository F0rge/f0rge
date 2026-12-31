import { describe, expect, it } from 'vitest'
import { signalRoute } from './query'
import { daysEnding } from './calendar'
const today = '2026-12-31'
const route = (query: string) => signalRoute(new URLSearchParams(query), today)

describe('Signals links', () => {
  it('opens the selected analysis and recognises links to earlier advanced reports', () => {
    expect(route('')).toMatchObject({ view: 'patterns', size: 28, end: today })
    expect(route('tab=drivers&outcome=stress')).toMatchObject({ view: 'advanced', outcome: 'stress' })
    expect(route('tab=trends&start=2026-11-01').view).toBe('advanced')
    expect(route('tab=trends&outcome=overall').view).toBe('advanced')
    expect(route('tab=trends&outcome=stress&metric=sleep').view).toBe('trends')
    expect(route('tab=patterns&outcome=stress&window=7')).toMatchObject({ view: 'patterns', size: 7 })
    expect(route('tab=day&date=2026-11-21')).toMatchObject({ view: 'day', size: 29, end: '2026-11-21' })
  })
  it('does not accept duplicate chart measures, invalid periods, impossible or future dates', () => {
    expect(route('tab=trends&date=2026-02-29&end=2027-01-01&span=-1&metric=stress&with=stress')).toMatchObject({
      date: today,
      end: today,
      size: 7,
      compare: null,
    })
    expect(route('tab=trends&span=28&metric=bloating&with=sleep')).toMatchObject({
      size: 28,
      metric: 'bloating',
      compare: 'sleep',
    })
    expect(route('tab=patterns&until=2024-02-29&window=56').end).toBe('2024-02-29')
  })
  it('keeps local calendar days through leap days and clock changes', () => {
    expect(daysEnding('2024-03-01', 3)).toEqual(['2024-02-28', '2024-02-29', '2024-03-01'])
    expect(daysEnding('2026-10-26', 3)).toEqual(['2026-10-24', '2026-10-25', '2026-10-26'])
  })
})
