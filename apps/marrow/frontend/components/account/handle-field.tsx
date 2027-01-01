'use client'

import { Button, useDebouncedValue } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { useHandleAvailable } from '@/lib/api/hooks'

export function useHandleStatus(handle: string) {
  const normalized = handle.trim().toLowerCase().replace(/^@/, '')
  const valid = /^[a-z0-9_]{3,30}$/.test(normalized)
  const debounced = useDebouncedValue(valid ? normalized : '', 400)
  const availability = useHandleAvailable(debounced)

  if (!handle.trim()) return { normalized, state: 'empty' as const }
  if (!valid) return { normalized, state: 'invalid' as const }
  if (normalized !== debounced || availability.isFetching) return { normalized, state: 'checking' as const }
  if (availability.isError) return { normalized, state: 'error' as const, retry: availability.refetch }
  return { normalized, state: availability.data?.available ? 'available' as const : 'taken' as const }
}

const errors = {
  invalid: 'Use 3–30 letters, numbers or underscores.',
  taken: 'That handle is already taken.',
  error: 'Could not check availability.',
  checking: undefined,
  available: undefined,
  empty: undefined,
}

interface Props {
  value: string
  onChange: (value: string) => void
  status: ReturnType<typeof useHandleStatus>
  error: string | null
}

export function HandleField({ value, onChange, status, error }: Props) {
  return (
    <div>
      <TextInput
        label="Handle"
        placeholder="your_name"
        maxLength={31}
        autoComplete="off"
        spellCheck={false}
        autoCapitalize="none"
        value={value}
        onChange={(event) => onChange(event.currentTarget.value)}
        error={error || errors[status.state]}
      />
      <p className="mt-2 text-sm text-muted-foreground" role="status">
        {status.state === 'checking' && 'Checking availability… '}
        {status.state === 'available' && `@${status.normalized} is available. `}
        {status.state === 'empty' && 'A handle lets others find you. '}
        Once saved, your handle is permanent.
      </p>
      {status.state === 'error' && (
        <Button variant="link" type="button" onClick={() => void status.retry()} className="mt-2 text-sm underline">
          Check again
        </Button>
      )}
    </div>
  )
}
