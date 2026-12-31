'use client'

import { useState } from 'react'
import { ChevronDown, Trash2 } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { MarkerPicker } from './marker-picker'
import type { MarkerDraft, Issues } from './marker-data'

interface Props {
  draft: MarkerDraft
  index: number
  change: (patch: Partial<MarkerDraft>) => void
  remove: () => void
  issues?: Issues
}

export function Measure({ draft, index, change, remove, issues }: Props) {
  const [show, toggle] = useState(!!(draft.low || draft.high || draft.reference))
  const expanded = !!(show || issues?.low || issues?.high)
  return <fieldset className="lab-measure" data-field={draft.key} aria-label={'Marker ' + (index + 1)}>
    <div className="lab-marker-entry">
      <MarkerPicker draft={draft} onChange={change} error={issues?.name} />
      <Button type="button" className="rec-link" variant="ghost" aria-label={'Remove marker ' + (index + 1)} onClick={remove}>
        <Trash2 size={17} />
      </Button>
    </div>
    <div className="lab-values">
      {draft.qualitative ?
        <TextInput label="Text result" error={issues?.text} maxLength={200} value={draft.text}
          onChange={e => change({ text: e.currentTarget.value })} /> :
        <TextInput label="Result" error={issues?.value} inputMode="decimal" value={draft.value}
          onChange={e => change({ value: e.currentTarget.value })} />}
      <TextInput label="Unit" maxLength={40} value={draft.unit} onChange={e => change({ unit: e.currentTarget.value })} />
    </div>
    {!draft.qualitative && draft.text && <TextInput label="Result note" maxLength={200} value={draft.text}
      onChange={e => change({ text: e.currentTarget.value })} />}
    <div className="lab-options">
      <div className="lab-switch" role="group" aria-label="Result format">
        <Button type="button" variant="ghost" aria-pressed={!draft.qualitative}
          onClick={() => change({ qualitative: false })}>Number</Button>
        <Button type="button" variant="ghost" aria-pressed={draft.qualitative}
          onClick={() => change({ qualitative: true })}>Text</Button>
      </div>
      <Button type="button" className="rec-link" variant="ghost" aria-expanded={expanded} onClick={() => toggle(!show)}>
        Reference range<ChevronDown size={15} />
      </Button>
    </div>
    {expanded && <div className="lab-extras">
      <div className="lab-values">
        <TextInput label="Low" value={draft.low} inputMode="decimal" error={issues?.low}
          onChange={e => change({ low: e.currentTarget.value })} />
        <TextInput label="High" value={draft.high} inputMode="decimal" error={issues?.high}
          onChange={e => change({ high: e.currentTarget.value })} />
      </div>
      <TextInput label="Reference as written (optional)" maxLength={100} value={draft.reference}
        onChange={e => change({ reference: e.currentTarget.value })} />
    </div>}
  </fieldset>
}
