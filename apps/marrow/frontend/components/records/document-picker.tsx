'use client'

import { useRef, useState } from 'react'
import { FileText, Upload } from 'lucide-react'
import { Button, cn } from '@f0rge/ui'

interface Props {
  file?: File
  onChoose: (file: File) => void
  disabled?: boolean
}

export function DocumentPicker({ file, onChoose, disabled }: Props) {
  const input = useRef<HTMLInputElement>(null)
  const [dragging, setDragging] = useState(false)
  const [problem, setProblem] = useState('')
  const accepted = ['application/pdf', 'image/jpeg', 'image/png', 'image/webp']

  function choose(candidate?: File) {
    if (!candidate || disabled) return
    if (!accepted.includes(candidate.type) || !candidate.size) {
      setProblem('Choose a non-empty PDF, JPEG, PNG or WebP file.')
      return
    }
    setProblem('')
    onChoose(candidate)
  }

  return <>
    <input ref={input} hidden type="file" aria-label="Document" accept={accepted.join(',')} onChange={e => {
      choose(e.currentTarget.files?.[0])
      e.currentTarget.value = ''
    }} />
    <Button type="button" variant="ghost" disabled={disabled}
      className={cn('flex h-auto min-h-44 w-full min-w-0 flex-col gap-3 rounded-2xl bg-muted px-4 py-8 text-center whitespace-normal hover:bg-accent',
        dragging && 'outline-2 outline-primary')}
      onDragOver={e => { e.preventDefault(); setDragging(true) }} onDragLeave={() => setDragging(false)}
      onDrop={e => { e.preventDefault(); setDragging(false); choose(e.dataTransfer.files[0]) }}
      onClick={() => input.current?.click()}>
      {file ? <FileText className="size-7" /> : <Upload className="size-7" />}
      <span className="max-w-full text-base font-semibold [overflow-wrap:anywhere]">{file?.name ?? 'Choose a file or drop it here'}</span>
      <span className="text-sm font-normal text-muted-foreground">{file ? 'Choose another file' : 'PDF, JPEG, PNG or WebP'}</span>
    </Button>
    {problem && <p role="alert" className="text-sm text-destructive">{problem}</p>}
  </>
}
