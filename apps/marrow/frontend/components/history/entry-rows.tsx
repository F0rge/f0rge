'use client'

import Link from 'next/link'
import { ArrowRight, ChevronRight } from 'lucide-react'
import { FetchError } from '@f0rge/ui'
import { BRISTOL_TYPES } from '@/components/checkin/bristol-input'
import type { Entry } from '@/lib/api/types'
import {
  useDietTagCatalog, useEntryTrackerValues, useMedicationCatalog, useProtocol,
  useSupplementCatalog, useSymptomCatalog, useTrackers,
} from '@/lib/api/hooks'
import type { CollapseId } from '@/lib/checkin/card-order'
import { getScaleLabel } from '@/lib/checkin/scale-labels'

type Row = [section: CollapseId, title: string, value: string | null | undefined]
const yesNo = (value: boolean | null | undefined) => value == null ? null : value ? 'Yes' : 'No'
const list = (values: (string | null | undefined)[]) => values.filter(Boolean).join(', ')
const names = (catalog: { key: string; label: string }[] | undefined) => {
  const labels = new Map(catalog?.map(item => [item.key, item.label]))
  return (key: string) => labels.get(key) ?? key.replaceAll('_', ' ')
}

function stool(entry: Entry) {
  const status = entry.stool_status ?? (entry.stool_normal == null ? null : entry.stool_normal ? 'normal' : 'abnormal')
  if (status === 'none') return 'Skipped'
  if (!status) return null
  const hint = BRISTOL_TYPES.find(item => item.value === entry.bristol_type)?.hint
  return list([
    status === 'normal' ? 'Normal' : 'Abnormal',
    entry.bristol_type ? 'Type ' + entry.bristol_type : entry.stool_type,
    hint, entry.stool_completeness,
  ])
}

function useEntryRows(date: string, entry?: Entry | null) {
  const medicationCatalog = useMedicationCatalog(true)
  const symptomCatalog = useSymptomCatalog(true)
  const supplementCatalog = useSupplementCatalog(true)
  const tagCatalog = useDietTagCatalog(true)
  const meds = names(medicationCatalog.data)
  const symptom = names(symptomCatalog.data)
  const supplement = names(supplementCatalog.data)
  const tag = names(tagCatalog.data)
  const trackers = useTrackers(true)
  const values = useEntryTrackerValues(date)
  const protocol = useProtocol(date)
  const additional = entry
    ? [trackers, values, protocol, medicationCatalog, symptomCatalog, supplementCatalog, tagCatalog]
    : [trackers, values, protocol]
  const rows: Row[] = []
  if (entry) {
    const scale = (key: 'overall' | 'sleep_quality' | 'stress') =>
      entry[key] == null ? null : getScaleLabel(key, entry[key], entry.schema_version)
    rows.push(
      ['wellbeing', 'Wellbeing', scale('overall')],
      ['wellbeing', 'Sleep quality', scale('sleep_quality')],
      ['wellbeing', 'Stress', scale('stress')],
      ['wellbeing', 'Flare day', yesNo(entry.flare)],
      ['gut', 'Bloating', entry.bloating == null ? null : ['None', 'Mild', 'Moderate', 'Severe'][entry.bloating]],
      ['gut', 'Bowel movements', stool(entry)],
    )
    const symptoms = entry.symptoms_json ?? {}
    const events = entry.symptom_events ?? []
    for (const key of new Set([...Object.keys(symptoms), ...events.map(e => e.key)])) {
      const times = events.filter(e => e.key === key).map(e => [e.severity + '/10', e.time].filter(Boolean).join(' at '))
      if (symptoms[key] != null) rows.push(['symptoms', symptom(key), symptoms[key] + '/10'])
      if (times.length) rows.push(['symptoms', symptom(key) + ' readings', times.join(', ')])
    }
    rows.push(
      ['food', 'Diet tags', list(entry.effective_flags.map(tag))],
      ['food', 'All meals logged', yesNo(entry.meals_complete)],
      ['supplements', 'Supplements', list(entry.supplements.split(',').map(s => s.trim()).filter(Boolean).map(supplement)) || 'None taken'],
      ['medications', 'Medications', list(entry.medications.map(d => [d.time, meds(d.key), d.dose, d.reason].filter(Boolean).join(' ')))],
      ['trackers', 'Felt sick', yesNo(entry.sick)],
      ['trackers', 'Hot shower', yesNo(entry.hot_shower)],
      ['trackers', 'Caffeine servings', entry.caffeine_servings?.toString()],
      ['trackers', 'Alcohol units', entry.alcohol_units?.toString()],
    )
  }
  for (const value of values.data ?? []) {
    const tracker = trackers.data?.find(t => t.id === value.tracker_id)
    if (!tracker || (entry && tracker.is_seed && ['Alcohol units', 'Caffeine servings', 'Sick', 'Hot shower'].includes(tracker.name))) continue
    rows.push(['trackers', tracker.name, tracker.kind === 'binary' ? yesNo(Boolean(value.value)) :
      [value.value, tracker.unit].join(' ').trim()])
  }
  for (const item of protocol.data?.items ?? []) {
    // Protocol includes planned treatments even on days with no logs.
    if (!item.doses_per_day || (!entry && !item.doses_taken)) continue
    rows.push(['protocol', item.name, item.doses_taken + ' of ' + item.doses_per_day + ' doses'])
  }
  if (entry) rows.push(['notes', 'Notes', entry.notes])
  return { rows, failed: additional.filter(q => q.isError), pending: additional.some(q => q.isPending) }
}

export function EntryRows({ date, entry, review = false }: { date: string; entry?: Entry | null; review?: boolean }) {
  const { rows, failed, pending } = useEntryRows(date, entry)
  const recorded = !!entry || rows.length > 0
  return <>
    {!recorded && !pending && !failed.length && (review
      ? <p>No entry for this date. <Link className="underline" href={'/checkin/' + date}>Start check-in</Link></p>
      : <p>No entry for this day.</p>)}
    {review ? rows.map(([section, title, value], i) => (
      <Link key={i} href={'/checkin/' + date + '?jump=' + section} className="history-answer">
        <span>{title}</span><span className={value ? '' : 'text-muted-foreground'}>{value || 'Not recorded'}</span>
        <ChevronRight size={17} aria-hidden />
      </Link>
    )) : recorded && <dl>{rows.map(([, title, value], i) => value ? (
      <div key={i}><dt>{title}</dt><dd>{value}</dd></div>
    ) : null)}</dl>}
    {pending && <p role="status" className="text-sm text-muted-foreground">Loading details…</p>}
    {failed.length > 0 && <FetchError message="Some details couldn’t load."
      onRetry={() => failed.forEach(q => void q.refetch())} />}
    {!review && <>
      <Link className="history-action" href={'/checkin/' + date}>
        {entry ? 'Edit check-in' : 'Start check-in'}<ArrowRight size={17} aria-hidden />
      </Link>
      {recorded && <Link className="history-answer" href={'/history/' + date}>Review entry<ChevronRight size={17} aria-hidden /></Link>}
    </>}
  </>
}
