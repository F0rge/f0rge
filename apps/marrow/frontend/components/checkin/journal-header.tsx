import { useEffect, useRef, useState } from 'react'
import Link from 'next/link'
import { useSearchParams } from 'next/navigation'
import { Camera, Check, ChevronDown, ChevronRight, CircleAlert, Loader2, Undo2 } from 'lucide-react'
import { Button, cn } from '@f0rge/ui'
import { displayDay } from '@/lib/checkin/week'
import type { CollapseId } from '@/lib/checkin/card-order'
import type { CheckinBoardState } from './use-checkin-board-state'

export const sectionNames = {
  protocol: 'Treatment protocol',
  wellbeing: 'Wellbeing',
  gut: 'Gut',
  symptoms: 'Symptoms',
  food: 'Food & drinks',
  supplements: 'Supplements',
  medications: 'Medications',
  trackers: 'Trackers',
  notes: 'Notes',
}

export function SaveStatus({ state }: { state: CheckinBoardState }) {
  const { status, retry, conflict, errorMessage } = state.autosave
  return (
    <div className="save-status">
      {state.canUndo && (
        <Button
          size="icon"
          variant="ghost"
          onClick={state.undo}
          aria-label={state.undoLabel}
          title={state.undoLabel}
        >
          <Undo2 />
        </Button>
      )}
      <span role="status" aria-live="polite">
        {status === 'saving' && (
          <>
            <Loader2 className="size-4 animate-spin" />
            <span>Saving…</span>
          </>
        )}
        {status === 'saved' && (
          <>
            <Check size={17} />
            <span>Saved</span>
          </>
        )}
      </span>
      {status === 'error' && (
        <div role="alert" className="save-error">
          {conflict ? (
            <>
              <span>This entry changed elsewhere. Which version should you keep?</span>
              <Button variant="ghost" onClick={() => window.location.reload()}>
                Use other version
              </Button>
              <Button
                onClick={() => {
                  void state.autosave
                    .keepChanges()
                    .then(() => window.location.reload())
                    .catch(() => {
                      // The queue keeps the draft mounted and reports the failed save.
                    })
                }}
              >
                Keep my changes
              </Button>
            </>
          ) : (
            <>
              <span>{errorMessage ?? 'Unable to save this day.'}</span>
              <Button variant="ghost" className="text-destructive" onClick={retry}>
                <CircleAlert /> Retry
              </Button>
            </>
          )}
        </div>
      )}
    </div>
  )
}

interface HeaderProps {
  date: string
  state: CheckinBoardState
  hasProtocol: boolean
}

export function JournalHeader({ date, state, hasProtocol }: HeaderProps) {
  const [open, setOpen] = useState(false)
  const [pinned, setPinned] = useState(false)
  const trigger = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const anchor = useRef<HTMLDivElement>(null)
  const params = useSearchParams()
  const sections: CollapseId[] = [...state.visible]
  if (hasProtocol) sections.splice(sections.indexOf('wellbeing') + 1, 0, 'protocol')

  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => setPinned(entry.boundingClientRect.top < 0))
    if (anchor.current) observer.observe(anchor.current)
    return () => observer.disconnect()
  }, [])
  useEffect(() => {
    if (!open) return
    function outside(e: Event) {
      if (!menu.current?.contains(e.target as Node)) setOpen(false)
    }
    function key(e: KeyboardEvent) {
      if (e.key === 'Escape') {
        setOpen(false)
        trigger.current?.focus()
      }
    }
    document.addEventListener('pointerdown', outside)
    document.addEventListener('focusin', outside)
    document.addEventListener('keydown', key)
    return () => {
      document.removeEventListener('pointerdown', outside)
      document.removeEventListener('focusin', outside)
      document.removeEventListener('keydown', key)
    }
  }, [open])

  function go(id: CollapseId, field?: string | null, meal = false) {
    setOpen(false)
    if (state.isCardCollapsed(id)) state.toggleCardCollapsed(id)
    requestAnimationFrame(() => {
      if (meal) {
        document.getElementById('log-meal')?.click()
        return
      }
      const section = document.getElementById('section-' + id)
      const row = Array.from(section?.querySelectorAll<HTMLElement>('[data-field]') ?? []).find(
        (node) => node.dataset.field === field,
      )
      const input =
        row?.querySelector<HTMLElement>('input:checked,button[aria-pressed=true]') ??
        row?.querySelector<HTMLElement>('input,button')
      ;(row ?? section)?.scrollIntoView({ block: row ? 'center' : 'start' })
      ;(input ?? section?.querySelector('h2'))?.focus({ preventScroll: true })
    })
  }
  const jump = params.get('jump')
  const metric = params.get('metric')
  const opened = useRef<string | null>(null)
  useEffect(() => {
    const target = sections.find((s) => s === jump)
    if (!target || opened.current === jump) return
    const frame = requestAnimationFrame(() => {
      opened.current = jump
      go(target, metric)
    })
    return () => cancelAnimationFrame(frame)
  })
  return (
    <>
      <div className="pin-trigger" ref={anchor} />
      <div
        className={cn('journal-head', pinned && 'pinned')}
        data-testid="checkin-header"
        data-tour="checkin-header"
      >
        <h2>
          {pinned ? displayDay(date, { weekday: 'short', day: 'numeric', month: 'short' }) : 'Daily check-in'}
        </h2>
        <div className="journal-tools">
          <SaveStatus state={state} />
          {state.visible.includes('food') && (
            <Button
              className="log-shortcut"
              variant="ghost"
              aria-label="Log a meal"
              onClick={() => go('food', null, true)}
            >
              <Camera size={18} />
              <span>Log a meal</span>
            </Button>
          )}
          {sections.length > 1 && (
            <div className="jump" ref={menu}>
              <Button
                ref={trigger}
                className="jump-open"
                variant="ghost"
                aria-label="Sections"
                aria-expanded={open}
                aria-controls={open ? 'jump-options' : undefined}
                onClick={() => setOpen(!open)}
              >
                <span>Sections</span>
                <ChevronDown />
              </Button>
              {open && (
                <div className="jump-options" id="jump-options" role="group" aria-label="Jump to section">
                  {sections.map((id) => (
                    <Button variant="ghost" key={id} onClick={() => go(id)}>
                      {sectionNames[id]}
                      <ChevronRight />
                    </Button>
                  ))}
                  <Link href={'/history/' + date}>
                    Review entry
                    <ChevronRight size={16} />
                  </Link>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </>
  )
}
