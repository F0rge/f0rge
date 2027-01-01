'use client'

import { useId, useState } from 'react'
import { useDebouncedValue } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { useMarkerCatalog } from '@/lib/api/hooks'
import { canonicalKey, type MarkerDraft } from './marker-data'

interface MarkerPickerProps {
  draft: MarkerDraft
  onChange: (patch: Partial<MarkerDraft>) => void
  error?: string
}

export function MarkerPicker({ draft, onChange, error }: MarkerPickerProps) {
  const list = useId()
  const [typing, setTyping] = useState(false)
  const query = useDebouncedValue(typing ? draft.name.trim() : '', 250)
  const { data = [] } = useMarkerCatalog(query || undefined)

  return <div>
    <TextInput label="Marker" maxLength={200} list={list} autoComplete="off" error={error}
      placeholder="Find or add a marker" value={draft.name}
      onFocus={() => setTyping(true)}
      onChange={event => {
        const name = event.currentTarget.value
        const match = data.find(m => m.display_name.toLowerCase() === name.trim().toLowerCase() ||
          m.canonical_name === canonicalKey(name))
        onChange({
          name, canonical: match?.canonical_name ?? '', catalog: match?.id ?? 0,
          ...(match && !draft.unit ? { unit: match.common_units[0] ?? '' } : {}),
        })
      }} />
    <datalist id={list}>
      {data.map(m => <option key={m.id} value={m.display_name}>{m.common_units.join(', ')}</option>)}
    </datalist>
  </div>
}
