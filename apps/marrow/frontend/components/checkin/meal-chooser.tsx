'use client'

import { Button, DialogTitle } from '@f0rge/ui'
import { BookOpen, ChevronRight, PenLine } from 'lucide-react'
import { MealLibrary, type Shelf } from './meal-library-sheet'
import { MealPhotoActions } from './meal-photo-actions'
import type { MealSource } from './meal-draft'
import styles from './meal-logging.module.css'

interface MealOptionsProps {
  suspended?: boolean
  onStage: (sources: MealSource[]) => void
  onLibrary?: () => void
}

export function MealOptions({ onStage, onLibrary, suspended }: MealOptionsProps) {
  return (
    <MealPhotoActions suspended={suspended} onPhotos={(files) => onStage(files.map((file) => ({ kind: 'photo', file })))}>
      {onLibrary && (
        <Button type="button" variant="ghost" aria-haspopup="dialog" onClick={onLibrary}>
          <BookOpen />Library
        </Button>
      )}
      <Button type="button" variant="ghost" onClick={() => onStage([{ kind: 'manual' }])}>
        <PenLine />{onLibrary ? 'Type' : 'Type a meal'}
      </Button>
    </MealPhotoActions>
  )
}

interface MealChooserProps extends MealOptionsProps {
  initial: Shelf
  onResume?: () => void
}

export function MealChooser({ initial, onStage, onResume }: MealChooserProps) {
  return (
    <div className={styles.layout}>
      <div className={styles.chooser}>
        <DialogTitle tabIndex={-1} className={styles.heading}>Log a meal</DialogTitle>
        <MealOptions onStage={onStage} />
        {onResume && <Button type="button" variant="ghost" className={styles.link} onClick={onResume}>
          Resume draft<ChevronRight />
        </Button>}
        <p className={styles.support}>One meal per photo. You can review each one before saving.</p>
      </div>
      <MealLibrary initial={initial} onSelect={(source) => onStage([source])} />
    </div>
  )
}
