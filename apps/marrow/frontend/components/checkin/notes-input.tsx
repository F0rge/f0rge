'use client'

import { Textarea } from '@f0rge/ui/forms'
import { useFocusScrollIntoView } from '@/hooks/keyboard-viewport'

interface NotesInputProps {
  value: string
  onChange: (value: string) => void
  onBlur?: (value: string) => void
}

export function NotesInput({ value, onChange, onBlur }: NotesInputProps) {
  const onFocusScroll = useFocusScrollIntoView()
  const remaining = 500 - value.length
  return (
    <div className="space-y-2">
      <Textarea
        label="Notes (optional)"
        value={value}
        onChange={event => onChange(event.currentTarget.value)}
        onFocus={onFocusScroll}
        onBlur={event => onBlur?.(event.currentTarget.value)}
        placeholder="Anything else you noticed today?"
        minRows={3}
        maxLength={500}
        autosize
      />
      <p className={remaining < 50 ? 'text-right text-xs text-destructive' : 'text-right text-xs text-muted-foreground'}>
        {remaining} characters remaining
      </p>
    </div>
  )
}
