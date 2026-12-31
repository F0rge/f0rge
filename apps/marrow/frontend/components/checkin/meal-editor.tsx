'use client'

import { useState } from 'react'
import { Button, DialogTitle } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { Check, ChevronDown, ChevronRight } from 'lucide-react'
import { useConnections, useGroups } from '@/lib/api/hooks/social'
import { TagPeoplePicker } from './tag-people-picker'
import { MealTimeField } from './meal-time-chips'
import { MealIngredients } from './meal-ingredients'
import { MealSelection } from './meal-selection'
import { MealLibrary } from './meal-library-sheet'
import { DietFlagPills } from './diet-flag-pills'
import { draftIssue, type MealDraft } from './meal-draft'
import styles from './meal-logging.module.css'

interface MealEditorProps {
  date: string
  batch: MealDraft[]
  setBatch: (drafts: MealDraft[]) => void
  onCancel: () => void
  onSave: () => void
  busy: boolean
  error: string
}

export function MealEditor({ date, batch, setBatch, onCancel, onSave, busy, error }: MealEditorProps) {
  const [selected, select] = useState(0)
  const [issue, warn] = useState<ReturnType<typeof draftIssue>>(null)
  const [search, setSearch] = useState(false)
  const index = Math.min(selected, batch.length - 1)
  const draft = batch[index]
  const { source } = draft
  const multi = batch.length > 1
  const photo = source.kind === 'photo'
  const people = useConnections()
  const groups = useGroups()
  const connections = people.data?.accepted ?? []
  const joined = (groups.data ?? []).filter((group) => group.my_status === 'joined')

  function update(patch: Partial<MealDraft>) {
    setBatch(batch.map((item, n) => n === index ? { ...item, ...patch } : item))
    warn(null)
  }

  function navigate(next: number) {
    warn(null)
    setSearch(false)
    select(next)
  }

  function submit() {
    const invalid = batch.findIndex((item) => draftIssue(date, item))
    if (invalid < 0) { onSave(); return }
    const problem = draftIssue(date, batch[invalid])
    navigate(invalid)
    warn(problem)
    if (problem) requestAnimationFrame(() => document.getElementById(problem.field)?.focus())
  }

  return (
    <fieldset className={styles.layout} disabled={busy} aria-busy={busy}>
      <MealSelection batch={batch} index={index} setBatch={setBatch} navigate={navigate} update={update} date={date} />
      <div className={styles.compose} key={index}>
        <DialogTitle tabIndex={-1} className={styles.heading}>
          {multi ? `Meal ${index + 1} of ${batch.length}` : 'Log a meal'}
        </DialogTitle>
        {'meal' in source ? (
          <div className="grid gap-2">
            <strong>{draft.name}</strong>
            <DietFlagPills flags={source.meal.diet_flags} />
            <p className={styles.support}>{draft.ingredients.join(', ')}</p>
            <Button type="button" variant="ghost" className={styles.link}
              onClick={() => update({ source: { kind: 'manual' } })}>
              Customize as a typed meal<ChevronRight />
            </Button>
          </div>
        ) : <TextInput id="meal-name" label={photo ? 'Meal name (optional)' : 'Meal name'}
          maxLength={200} autoComplete="off" placeholder="What did you have?" value={draft.name}
          error={issue?.field === 'meal-name' ? issue.message : undefined}
          onChange={(e) => update({ name: e.currentTarget.value })} />}
        <MealTimeField date={date} value={draft.time} onChange={(time) => update({ time })}
          error={issue?.field === 'meal-time' ? issue.message : undefined} />
        {source.kind === 'manual' && <>
          <Button type="button" variant="ghost" className={styles.link} aria-expanded={search}
            onClick={() => setSearch(!search)}>
            {search ? 'Close meal search' : 'Use a dish from the library'}<ChevronDown />
          </Button>
          {search && <MealLibrary initial="library" onSelect={(choice) => {
            if (!('meal' in choice)) return
            update({ name: choice.kind === 'library' ? choice.meal.name : choice.meal.dish_name,
              ingredients: choice.meal.ingredients ?? [], ingredient: '' })
            setSearch(false)
          }} />}
          <MealIngredients draft={draft} update={update} error={issue?.field.startsWith('meal-ingredient') ? issue.message : undefined} />
        </>}
        {photo && <p className={styles.support}>Open the saved meal to review any ingredients found.</p>}
        {(connections.length > 0 || joined.length > 0) && (
          <details className={styles.disclosure}>
            <summary>With <small>{[...draft.taggedHandles.map((h) => '@' + h),
              ...joined.filter((g) => draft.taggedGroupIds.includes(g.id)).map((g) => g.name)].join(', ') || 'Tag people'}</small>
              <ChevronDown size={16} /></summary>
            <p className={styles.support}>Saving shares this meal with the people you tag.</p>
            <TagPeoplePicker mode="local" connections={connections} groups={joined}
              selectedHandles={draft.taggedHandles} selectedGroupIds={draft.taggedGroupIds}
              onChangeHandles={(taggedHandles) => update({ taggedHandles })}
              onChangeGroupIds={(taggedGroupIds) => update({ taggedGroupIds })} />
          </details>
        )}
        {error && <p role="alert" className={styles.error}>{error}</p>}
        <div className={styles.actions}>
          <Button type="button" variant="ghost" className={styles.link} onClick={onCancel}>Cancel</Button>
          {index < batch.length - 1 && <Button type="button" variant="ghost" className={styles.subtle}
            onClick={() => navigate(index + 1)}>Next<ChevronRight /></Button>}
          <Button type="button" className={styles.primary} onClick={submit} disabled={busy}>
            <Check />{busy ? 'Saving…' : multi ? `Save ${batch.length} meals` : 'Save meal'}
          </Button>
        </div>
      </div>
    </fieldset>
  )
}
