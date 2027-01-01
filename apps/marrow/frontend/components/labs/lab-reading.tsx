import type { LabMarker } from '@/lib/api/types'
import { flag } from './lab-data'

export function LabReading({ reading }: { reading: LabMarker }) {
  const mark = flag(reading)
  return <span className="lab-reading">
    <strong>{reading.value ?? reading.value_text ?? '—'}</strong>
    {reading.unit && ' ' + reading.unit}
    {reading.value != null && reading.value_text && <small className="block">{reading.value_text}</small>}
    {mark && <b className="lab-outlier">{mark}</b>}
  </span>
}
