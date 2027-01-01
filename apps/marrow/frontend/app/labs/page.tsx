'use client'

import { Suspense, useMemo, useRef, useState } from 'react'
import { Button, FetchError, Input, formatDisplayDate, useDebouncedValue } from '@f0rge/ui'
import { ChevronRight, Paperclip, Pin, Search, Upload, X } from 'lucide-react'
import { toast } from 'sonner'
import { useLabs, useMarkerCatalog } from '@/lib/api/hooks'
import type { ExtractionResult, Lab } from '@/lib/api/types'
import { PageShell } from '@/components/layout/page-shell'
import { RecordHeader, RecordLayout } from '@/components/records/record-layout'
import { RecordSkeleton } from '@/components/records/record-loading'
import { useRecordRoute } from '@/components/records/use-record-route'
import { flag, markerHistory, markersWithResults, resultText, type Marker } from '@/components/labs/lab-data'
import { LabForm } from '@/components/labs/lab-form'
import { LabUpload } from '@/components/labs/lab-upload'
import { ReportDetail } from '@/components/labs/lab-report'
import { MarkerDetail } from '@/components/labs/marker-detail'
import { usePinnedMarkers } from '@/components/labs/pinned-markers'
import Loading from './loading'
import '@/components/labs/labs.css'

const views = [['reports', 'By report'], ['markers', 'By marker']] as const
const normalize = (s?: string | null) => s?.trim().toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '') ?? ''

interface Row {
  key: string
  name: string
  lab?: Lab
  marker?: Marker
}

function Labs() {
  const { id, view, form, navigate, expanded, allReadings } = useRecordRoute()
  const byMarker = view === 'markers'
  const selected = byMarker ? 'markers' : 'reports'
  const [query, filter] = useState('')
  const [extracted, setExtracted] = useState<ExtractionResult>()
  const search = useRef<HTMLInputElement>(null)
  const { pinned } = usePinnedMarkers()
  const reports = useLabs()
  const catalog = useMarkerCatalog()
  const term = normalize(query)
  const debounced = useDebouncedValue(byMarker ? query.trim() : '', 250)
  const aliases = useMarkerCatalog(debounced || undefined)
  const history = useMemo(() => markerHistory(reports.data ?? []), [reports.data])
  const matches = term && normalize(debounced) === term ? aliases.data : undefined
  const markers = useMemo(() => markersWithResults(history, [
    ...catalog.data ?? [], ...matches ?? [],
  ]), [history, catalog.data, matches])
  const matchedIds = new Set(matches?.map(item => item.id))
  const rows: Row[] = byMarker
    ? markers.filter(m => [m.display_name, m.canonical_name, ...m.common_units].some(s => normalize(s).includes(term)) ||
      matchedIds.has(m.id))
      .map(marker => ({ key: String(marker.id), name: marker.display_name, marker }))
    : (reports.data ?? []).filter(lab => [
      lab.name, lab.type, lab.lab_location, lab.lab_date, ...lab.markers.map(m => m.display_name),
    ].some(s => normalize(s).includes(term))).map(lab => ({ key: String(lab.id), name: lab.name, lab }))
  const chosen = rows.find(row => row.key === id)
  const active = chosen ?? rows[0]
  const editing = form === 'edit' ? chosen?.lab : undefined
  const showAll = expanded || (!!chosen && rows.indexOf(chosen) >= 6)
  const loading = reports.isLoading || (byMarker && catalog.isLoading)
  const searchLabel = byMarker ? 'Search markers' : 'Search reports'

  function select(next: string, key: string | null = null) {
    if (selected !== next) filter('')
    navigate({ recView: next, recId: key, recMore: selected === next && expanded ? 'yes' : null,
      recReadings: null, recForm: null })
  }

  function start(mode: string, key?: string) {
    setExtracted(undefined)
    navigate({ recForm: mode, recId: key ?? id })
  }

  function cancel() {
    setExtracted(undefined)
    navigate({ recForm: null }, true)
  }

  function saved(report?: Lab, edit = false) {
    filter('')
    setExtracted(undefined)
    navigate({ recView: 'reports', recId: report ? String(report.id) : null,
      recMore: null, recReadings: null, recForm: edit ? 'edit' : null }, true)
  }

  function searchFor(value: string) {
    filter(value)
    navigate({ recId: null, recMore: null, recReadings: null }, true)
  }

  if (form === 'upload') return <LabUpload cancel={cancel} review={results => {
    setExtracted(results)
    navigate({ recForm: 'labs' }, true)
  }} saved={lab => {
    toast.success('Report saved. Check it against the original.')
    saved(lab, true)
  }} />
  if (form === 'labs' && byMarker && loading) return <RecordSkeleton />
  if (form === 'labs' || editing) return <LabForm key={editing?.id ?? 'new'}
    existing={editing} preset={chosen?.marker} extracted={editing ? undefined : extracted}
    onSave={saved} cancel={cancel} />

  const index = <>
    <div className="lab-search">
      <Search size={17} aria-hidden />
      <Input ref={search} type="search" autoComplete="off" placeholder={searchLabel} aria-label={searchLabel}
        value={query} onChange={event => searchFor(event.currentTarget.value)} />
      {query && <Button variant="ghost" aria-label="Clear search" onClick={() => { searchFor(''); search.current?.focus() }}>
        <X size={16} />
      </Button>}
    </div>
    {!rows.length && <p role="status" className="rec-status">
      {query ? 'No matches. Try another name.' : byMarker ? 'No markers yet. Record a result to add one.' :
        'No reports yet. Record a result or upload a file.'}
    </p>}
    {rows.slice(0, showAll ? undefined : 6).map(row => {
      const flags = row.lab?.markers.filter(m => flag(m)).length ?? 0
      const latest = row.marker && history.get(row.key)?.find(item => !item.review)
      return <Button key={row.key} className="rec-row" variant="ghost" aria-current={row === active || undefined}
        onClick={() => select(selected, row.key)}>
        <span>{row.name}
          {row.lab ? <small>{formatDisplayDate(row.lab.lab_date)}
            {row.lab.attachment_path && <Paperclip aria-label="Attached file" size={13} />}</small>
            : <small>{latest ? resultText(latest.reading) : 'No reviewed results'}</small>}
        </span>
        {row.lab?.review_status === 'needs_review' ? <b className="lab-outlier">Needs review</b>
          : flags > 0 ? <b className="lab-outlier">{flags} flagged</b> : null}
        {byMarker && pinned.includes(row.key) && <Pin size={14} aria-label="Pinned" />}
        <ChevronRight size={16} />
      </Button>
    })}
    {!showAll && rows.length > 6 && <Button className="rec-link" variant="ghost" onClick={() => navigate({ recMore: 'yes' })}>
      Show more
    </Button>}
  </>

  return <>
    <RecordHeader title="Labs" views={views} selected={selected} onChange={next => select(next)}>
      <Button variant="ghost" className="rec-secondary" onClick={() => start('labs')}>Record result</Button>
      <Button className="rec-primary" onClick={() => start('upload')}><Upload size={16} />Upload</Button>
    </RecordHeader>
    {reports.isError ? <FetchError message="Failed to load reports." onRetry={() => reports.refetch()} /> :
      loading ? <RecordSkeleton /> : <>
        {byMarker && catalog.isError && <FetchError message="Could not load the marker catalogue." onRetry={() => catalog.refetch()} />}
        {id && !chosen && !term && <p role="status" className="rec-status">That record is no longer available.</p>}
        <RecordLayout open={!!chosen} back={() => select(selected)} backLabel={byMarker ? 'Back to markers' : 'Back to reports'} index={index}>
          {active?.marker ? <MarkerDetail key={active.key} marker={active.marker} readings={history.get(active.key) ?? []}
            allReadings={allReadings} showMore={() => navigate({ recReadings: 'yes' })}
            open={key => select('reports', key)} add={() => start('labs', active.key)} /> :
            active?.lab && <ReportDetail key={active.key} report={active.lab} history={history} onDelete={() => saved()}
              edit={() => start('edit', active.key)} open={key => select('markers', key)} />}
        </RecordLayout>
      </>}
  </>
}

export default function LabsPage() {
  return <Suspense fallback={<Loading />}>
    <PageShell className="rec-page lab-page"><Labs /></PageShell>
  </Suspense>
}
