import { describe, expect, it } from 'vitest'
import type { SymptomEvent } from '@/lib/api/types'
import { saveSymptomTime, withoutSymptom } from './symptom-picker'

const morning: SymptomEvent = { key: 'headache', time: '08:00', severity: 3 }
const other: SymptomEvent = { key: 'fatigue', time: '10:00', severity: 0 }
const legacy: SymptomEvent = { key: 'headache', severity: 5 }

describe('timed symptoms', () => {
  it('orders times by wall clock, allowing two symptoms in the same minute', () => {
    const next = { ...morning, time: '10:00', severity: 10 }
    const previous = [legacy, other, morning]
    expect(saveSymptomTime(previous, next).events).toEqual([morning, other, next, legacy])
    expect(previous).toEqual([legacy, other, morning])
  })

  it('rejects duplicate times for one symptom but permits an edit at the original time', () => {
    const next = { ...morning, severity: 0 }
    expect(saveSymptomTime([morning, other], next).error).toMatch(/already/)
    expect(saveSymptomTime([morning, other], next, morning).events).toEqual([next, other])
  })

  it('rejects invalid wall-clock values and stale edits after undo', () => {
    for (const time of ['', '24:00', '11:60', '9:20', '09:31:30']) {
      expect(saveSymptomTime([], { ...morning, time }).error).toBe('Choose a time.')
    }
    expect(saveSymptomTime([other], morning, morning).error).toMatch(/changed/)
  })

  it('can assign a time to an old record without changing its severity', () => {
    const next = { ...legacy, time: '00:00' }
    expect(saveSymptomTime([other, legacy], next, legacy).events).toEqual([next, other])
  })

  it('removes only the selected daily score and its events in one reversible change', () => {
    const scores = { headache: 0, fatigue: 3 }
    const events = [other, morning, legacy]
    expect(withoutSymptom('headache', scores, events)).toEqual({ scores: { fatigue: 3 }, events: [other] })
    expect(scores).toEqual({ headache: 0, fatigue: 3 })
    expect(events).toEqual([other, morning, legacy])
  })
})
