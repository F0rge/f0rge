'use client'

import Link from 'next/link'
import { Button, formatDisplayDate } from '@f0rge/ui'
import { ArrowUpRight, ChevronRight, Pin, PinOff } from 'lucide-react'
import { LabReading } from './lab-reading'
import { ResultChart } from './lab-chart'
import type { Marker, Observation } from './lab-data'
import { usePinnedMarkers } from './pinned-markers'

interface Props {
  marker: Marker
  readings: Observation[]
  open: (id: string) => void
  add: () => void
  allReadings: boolean
  showMore: () => void
}

export function MarkerDetail({ marker, readings, open, add, allReadings, showMore }: Props) {
  const { pinned, toggle } = usePinnedMarkers()
  const saved = pinned.includes(String(marker.id))
  return <>
    <div className="lab-detail-title">
      <h2 tabIndex={-1}>{marker.display_name}</h2>
      <Button variant="ghost" className="rec-secondary" aria-pressed={saved} onClick={() => toggle(String(marker.id))}>
        {saved ? <PinOff size={15} /> : <Pin size={15} />}{saved ? 'Unpin' : 'Pin to Signals'}
      </Button>
    </div>
    <ResultChart readings={readings} name={marker.display_name} />
    <div className="lab-result-list">
      {readings.slice(0, allReadings ? undefined : 5).map(({ date, report, reading, review }) =>
        <Button variant="ghost" className="rec-result lab-history-line" key={reading.id} onClick={() => open(String(report))}>
          <span>{formatDisplayDate(date)}{review && <b className="lab-outlier">Needs review</b>}</span>
          <LabReading reading={reading} />
          <ChevronRight size={16} />
        </Button>)}
      {!allReadings && readings.length > 5 && <Button className="rec-link" variant="ghost"
        onClick={showMore}>Show more</Button>}
    </div>
    <div className="lab-links">
      {saved && <Link className="rec-link inline-flex min-h-11 items-center gap-1" href="/signals?tab=trends&pinned=yes#pinned-markers">
        Open pinned markers<ArrowUpRight size={15} />
      </Link>}
      <Button className="rec-link" variant="ghost" onClick={add}>Record this marker</Button>
    </div>
  </>
}
