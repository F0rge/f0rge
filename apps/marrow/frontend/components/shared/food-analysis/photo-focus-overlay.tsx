'use client'

import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { ArrowLeft } from 'lucide-react'
import { Button, Dialog, DialogContent, formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { useUpdatePhotoLabel, useUpdatePhotoMealTime } from '@/lib/api/hooks'
import type { Photo } from '@/lib/api/types'
import { mealClock, mealsInTimeOrder, savedMealTime } from '@/components/checkin/meal-draft'
import { MealHero } from './meal-hero'
import { MealDetails } from './meal-details'
import styles from '@/components/checkin/meal-logging.module.css'

interface PhotoFocusOverlayProps {
  photoId: number | null
  photos: Photo[]
  mode?: 'view' | 'edit'
  onClose: () => void
  onSelectPhoto: (id: number) => void
  date?: string
}

export function PhotoFocusOverlay({ photoId, photos, ...props }: PhotoFocusOverlayProps) {
  const photo = photos.find((item) => item.id === photoId)
  if (!photo) return null
  const ordered = photos.every((item) => item.entry_id === photo.entry_id) ? mealsInTimeOrder(photos) : photos
  return <MealDialog key={photo.id} {...props} photo={photo} photos={ordered} />
}

interface MealDialogProps extends Omit<PhotoFocusOverlayProps, 'photoId'> {
  photo: Photo
}

function MealDialog({ photo, photos, date, mode = 'edit', onClose, onSelectPhoto }: MealDialogProps) {
  const saved = savedMealTime(photo.meal_time)
  const day = date ?? photo.filename?.match(/^(\d{4}-\d{2}-\d{2})_photo-/)?.[1] ??
    formatLocalDate(saved ?? savedMealTime(photo.created_at) ?? new Date())
  const originalTime = saved ? mealClock(saved) : ''
  const [name, setName] = useState(photo.label ?? '')
  const [time, setTime] = useState(originalTime)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const client = useQueryClient()
  const updateLabel = useUpdatePhotoLabel()
  const updateTime = useUpdatePhotoMealTime()
  const editing = mode === 'edit'
  const changed = name.trim() !== (photo.label ?? '') || time !== originalTime

  // Keep the existing autosave behavior when switching meals, using Escape or leaving.
  async function leave(next?: number) {
    if (busy) return
    if (changed && editing) {
      const moment = new Date(day + 'T' + time)
      if (time !== originalTime && (!time || mealClock(moment) !== time)) {
        setError('Choose a valid meal time.')
        document.getElementById('meal-time')?.focus()
        return
      }
      setBusy(true)
      try {
        if (name.trim() !== (photo.label ?? '')) {
          await updateLabel.mutateAsync({ photoId: photo.id, label: name.trim() })
          void client.invalidateQueries({ queryKey: ['meals', 'recent'] })
        }
        if (time !== originalTime) {
          await updateTime.mutateAsync({ photoId: photo.id, mealTime: moment.toISOString() })
        }
      } catch (reason) {
        handleMutationError(reason, 'Couldn’t save changes. Try again.')
        setBusy(false)
        return
      }
    }
    if (next != null) onSelectPhoto(next)
    else onClose()
  }

  return (
    <Dialog open onOpenChange={(open) => { if (!open) void leave() }}>
      <DialogContent className={styles.dialog} showCloseButton={false}
        initialFocus={() => document.getElementById('meal-details-heading')}>
        <div className={styles.back}>
          <Button type="button" className={styles.link} variant="ghost" disabled={busy} onClick={() => void leave()}>
            <ArrowLeft />Back
          </Button>
          <span>{formatDisplayDate(day)}</span>
        </div>
        <fieldset className={styles.layout} disabled={busy}>
          <MealHero photos={photos} photo={photo} onSelect={(id) => void leave(id)} onDismiss={() => void leave()} />
          <MealDetails date={day} photo={photo} editing={editing} name={name} setName={setName}
            time={time} setTime={(value) => { setTime(value); setError('') }} timeError={error}
            changed={changed} onClose={onClose} onSave={() => void leave()} />
        </fieldset>
      </DialogContent>
    </Dialog>
  )
}
