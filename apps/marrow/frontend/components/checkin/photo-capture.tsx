'use client'

import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, ArrowRight, ChevronRight } from 'lucide-react'
import { Button, Dialog, DialogContent, formatDisplayDate } from '@f0rge/ui'
import { MealChooser, MealOptions } from './meal-chooser'
import { MealEditor } from './meal-editor'
import { newMeal, type MealDraft, type MealSource } from './meal-draft'
import { useMealSession, type MealSessionProps } from './meal-session'
import type { Shelf } from './meal-library-sheet'
import { RecentMealsStrip } from './recent-meals-strip'
import styles from './meal-logging.module.css'

interface PhotoCaptureProps extends MealSessionProps {
  children?: ReactNode
  collapsed: boolean
}

export function PhotoCapture({ children, collapsed, ...session }: PhotoCaptureProps) {
  const { date } = session
  const { save, busy, error, clearError } = useMealSession(session)
  const [shelf, setShelf] = useState<Shelf | null>(null)
  const [batch, setBatch] = useState<MealDraft[]>([])
  // The client is cleared on account changes. Never persist photos or notes in browser storage.
  const client = useQueryClient()
  const draftKey = ['parked-meals', date]
  const { data: parked = [] } = useQuery<MealDraft[][]>({
    queryKey: draftKey,
    queryFn: () => [],
    enabled: false,
    gcTime: Infinity,
  })
  function setParked(next: MealDraft[][]) {
    client.setQueryData(draftKey, next)
  }
  const dialog = useRef<HTMLDivElement>(null)
  const editing = batch.length > 0
  const open = !!shelf || editing

  useLayoutEffect(() => {
    if (!open || !dialog.current) return
    dialog.current.scrollTop = 0
    dialog.current.querySelector<HTMLElement>('[data-slot=dialog-title]')?.focus({ preventScroll: true })
  }, [open, editing])

  function leave(keep: boolean) {
    if (busy) return
    if (editing && keep) setParked([...parked, batch])
    setBatch([])
    setShelf(null)
    clearError()
  }

  function stage(sources: MealSource[]) {
    clearError()
    setBatch(sources.map((source) => newMeal(date, source)))
  }

  function resume(index: number) {
    setBatch(parked[index])
    setParked(parked.filter((_, n) => n !== index))
  }

  function submitted(remaining: MealDraft[]) {
    setBatch(remaining)
    if (!remaining.length) setShelf(null)
  }

  return (
    <>
      <div>
        <Button
          type="button"
          variant="ghost"
          id="log-meal"
          className={styles.link}
          aria-haspopup="dialog"
          aria-expanded={open}
          disabled={busy}
          onClick={() => setShelf('recent')}
        >
          Log a meal
          <ArrowRight />
        </Button>
        <fieldset disabled={busy}>
          {!collapsed && (
            <MealOptions suspended={open || busy} onStage={stage} onLibrary={() => setShelf('library')} />
          )}
          {parked.map((drafts, index) => (
            <Button
              type="button"
              key={index}
              variant="ghost"
              className={styles.row}
              onClick={() => resume(index)}
            >
              <span className={styles.title}>
                Resume {drafts.length > 1 ? `${drafts.length} meals` : drafts[0].name || 'meal draft'}
              </span>
              <ChevronRight />
            </Button>
          ))}
        </fieldset>
      </div>
      {children}
      <RecentMealsStrip
        date={date}
        busy={busy}
        onBrowse={() => setShelf('recent')}
        onRepeat={(meal) => void save([newMeal(date, { kind: 'recent', meal })], submitted)}
      />
      {!open && busy && (
        <p role="status" className={styles.support}>
          Logging meal…
        </p>
      )}
      <Dialog
        open={open}
        onOpenChange={(next) => {
          if (!next) leave(true)
        }}
      >
        <DialogContent
          ref={dialog}
          className={styles.dialog}
          showCloseButton={false}
          initialFocus={() => dialog.current?.querySelector<HTMLElement>('[data-slot=dialog-title]') ?? null}
        >
          <div className={styles.back}>
            <Button
              type="button"
              variant="ghost"
              className={styles.link}
              disabled={busy}
              onClick={() => {
                if (editing && shelf) {
                  setParked([...parked, batch])
                  setBatch([])
                  clearError()
                } else leave(true)
              }}
            >
              <ArrowLeft />
              Back to {editing && shelf ? 'meals' : 'check-in'}
            </Button>
            <span>{formatDisplayDate(date)}</span>
          </div>
          {editing ? (
            <MealEditor
              batch={batch}
              setBatch={setBatch}
              date={date}
              busy={busy}
              error={error}
              onCancel={() => leave(false)}
              onSave={() => void save(batch, submitted)}
            />
          ) : (
            <MealChooser
              initial={shelf ?? 'recent'}
              onStage={stage}
              onResume={parked.length ? () => resume(parked.length - 1) : undefined}
            />
          )}
        </DialogContent>
      </Dialog>
    </>
  )
}
