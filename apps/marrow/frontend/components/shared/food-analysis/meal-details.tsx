'use client'

import { useState } from 'react'
import { Check, Eye, EyeOff, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { Button, DialogTitle } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { handleMutationError } from '@f0rge/ui/api'
import { usePhotoAnalysis, useUpdatePhotoVisibility, useDeletePhoto } from '@/lib/api/hooks'
import type { Photo } from '@/lib/api/types'
import { MealTimeField } from '@/components/checkin/meal-time-chips'
import { photoHasImage } from '@/components/checkin/meal-icon-thumb'
import { MealCompanionsSection } from '@/components/checkin/meal-companions-section'
import { PhotoAnalysis } from './photo-analysis'
import { PhotoDietTagsSection } from './photo-diet-tags-section'
import styles from '@/components/checkin/meal-logging.module.css'

interface MealDetailsProps {
  date: string
  photo: Photo
  editing: boolean
  name: string
  setName: (name: string) => void
  time: string
  setTime: (time: string) => void
  timeError: string
  changed: boolean
  onClose: () => void
  onSave: () => void
}

export function MealDetails({
  date, photo, editing, name, setName, time, setTime, timeError, changed, onClose, onSave,
}: MealDetailsProps) {
  const sharedMeal = photo.source_photo_id != null || photo.tagged_by_handle != null
  const { data: analysis } = usePhotoAnalysis(photo.id, { sharedMeal })
  const visibility = useUpdatePhotoVisibility()
  const remove = useDeletePhoto()
  const [confirm, ask] = useState(false)
  const dish = analysis?.dish_name || photo.dish_name
  const hidden = photo.hidden_at != null
  const confidence = analysis?.dish_confidence
  const hasImage = photoHasImage(photo)

  async function removeMeal() {
    try {
      await remove.mutateAsync(photo.id)
      toast.success('Meal removed')
      onClose()
    } catch (reason) {
      handleMutationError(reason, 'Couldn’t remove the meal. Try again.')
    }
  }

  return (
    <div className={styles.compose}>
      <DialogTitle tabIndex={-1} id="meal-details-heading" className={styles.heading}>Meal details</DialogTitle>
      {editing ? <TextInput id="meal-name" label="Meal name" value={name} maxLength={200} autoComplete="off"
        placeholder={dish || 'What did you have?'} onChange={(e) => setName(e.currentTarget.value)} /> :
        <strong>{name || dish || 'Untitled meal'}</strong>}
      {hasImage && dish && (
        <div className={styles.flex}>
          <span className={styles.support}>
            {dish}{confidence != null && ` (${Math.round(confidence * 100)}% confidence)`}
          </span>
          {editing && name !== dish && <Button type="button" variant="ghost" className={styles.link}
            onClick={() => setName(dish)}>Use name</Button>}
        </div>
      )}
      {editing ? <MealTimeField date={date} value={time} onChange={setTime} error={timeError} /> : <span>{time}</span>}
      <PhotoAnalysis photoId={photo.id} mode={editing ? 'edit' : 'view'} hideTitle isSharedMeal={sharedMeal} />
      <div>
        <PhotoDietTagsSection photo={photo} readOnly={!editing} />
        <MealCompanionsSection photo={photo} variant={editing ? 'editor' : 'compact'} hasUnsavedChanges={changed} />
      </div>
      {editing && (
        <>
          <div className={styles.flex}>
            <span className={styles.support}>{hidden && changed ? 'Save changes before sharing.' :
              hidden ? 'Hidden from profile' : 'On your profile'}</span>
            <Button type="button" variant="ghost" className={styles.link} disabled={visibility.isPending || (hidden && changed)}
              onClick={() => visibility.mutate({ photoId: photo.id, hidden: !hidden }, {
                onError: (reason) => handleMutationError(reason, 'Couldn’t update profile visibility.'),
              })}>
              {hidden ? <Eye /> : <EyeOff />}{hidden ? 'Show on profile' : 'Hide from profile'}
            </Button>
          </div>
          {!confirm && <Button type="button" variant="ghost" className={styles.danger} onClick={() => ask(true)}>
            <Trash2 />Remove meal
          </Button>}
        </>
      )}
      {confirm ? <div role="group" aria-label="Confirm meal removal" className="grid gap-2">
        <p>Remove this meal{hasImage ? ' and its photo' : ''} from this day? This can’t be undone.</p>
        <div className={styles.tools}>
          <Button type="button" variant="ghost" className={styles.subtle} disabled={remove.isPending}
            onClick={() => ask(false)}>Keep meal</Button>
          <Button type="button" variant="ghost" className={styles.danger} disabled={remove.isPending}
            onClick={() => void removeMeal()}>Remove meal</Button>
        </div>
      </div> : <div className={styles.actions}>
        {changed && <Button type="button" variant="ghost" className={styles.link} onClick={onClose}>
          Discard name and time
        </Button>}
        <Button type="button" className={styles.primary} onClick={onSave}>
          <Check />{changed ? 'Save changes' : 'Done'}
        </Button>
      </div>}
    </div>
  )
}
