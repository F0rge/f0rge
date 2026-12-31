'use client'

import { useEffect, useRef, useState } from 'react'
import { Button } from '@f0rge/ui'
import { ChevronDown, X } from 'lucide-react'
import { useMealPhotoGestures } from './meal-photo-gestures'
import { MealPhotoActions } from './meal-photo-actions'
import { LocalPreview, MealThumbnail } from './meal-thumbnail'
import { newMeal, type MealDraft } from './meal-draft'
import styles from './meal-logging.module.css'
import images from './meal-editor.module.css'

interface MealSelectionProps {
  batch: MealDraft[]
  index: number
  setBatch: (drafts: MealDraft[]) => void
  update: (patch: Partial<MealDraft>) => void
  navigate: (next: number) => void
  date: string
}

export function MealSelection({ batch, index, setBatch, navigate, update, date }: MealSelectionProps) {
  const [picker, setPicker] = useState<'change' | 'more' | null>(null)
  const [full, setFull] = useState(false)
  const active = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    active.current?.scrollIntoView({ block: 'nearest', inline: 'center' })
  }, [index])
  const { source } = batch[index]
  const photo = source.kind === 'photo'
  const multi = batch.length > 1
  const gestures = useMealPhotoGestures((offset) => {
    const next = index + offset
    if (!batch[next]) return
    navigate(next)
    setPicker(null)
  }, () => setFull(!full))

  function pick(files: File[]) {
    if (picker === 'more') {
      setBatch([...batch, ...files.map((file) => newMeal(date, { kind: 'photo', file }))])
      navigate(batch.length)
    } else {
      update({ source: { kind: 'photo', file: files[0] } })
    }
    setPicker(null)
  }

  return (
    <div className={styles.panel}>
      {multi && <div role="group" aria-label="Selected photos" className={images.strip}>
        {batch.map((item, n) => (
          <Button key={n} ref={index === n ? active : undefined} type="button" variant="ghost" aria-pressed={index === n}
            aria-label={`Photo ${n + 1} of ${batch.length}`} onClick={() => { navigate(n); setPicker(null) }}>
            {item.source.kind === 'photo' && <LocalPreview file={item.source.file} alt="" />}
          </Button>
        ))}
      </div>}
      {photo && (
        <>
          <Button type="button" variant="ghost" className={images.hero} aria-pressed={full}
            aria-label="Show full meal photo" {...gestures}>
            <LocalPreview file={source.file} alt="Meal preview" />
          </Button>
          <div className={styles.flex}>
            <Button type="button" className={styles.link} variant="ghost" aria-expanded={picker === 'change'}
              onClick={() => setPicker(picker === 'change' ? null : 'change')}>Change photo<ChevronDown /></Button>
            <Button type="button" className={styles.link} variant="ghost" onClick={() => {
              if (multi) {
                setBatch(batch.filter((_, i) => i !== index))
                navigate(Math.min(index, batch.length - 2))
              } else update({ source: { kind: 'manual' } })
              setPicker(null)
            }}><X />Remove photo</Button>
          </div>
          <Button type="button" className={styles.link} variant="ghost" aria-expanded={picker === 'more'}
            onClick={() => setPicker(picker === 'more' ? null : 'more')}>Include more photos<ChevronDown /></Button>
        </>
      )}
      {photo && picker && <MealPhotoActions single={picker === 'change'} onPhotos={pick} />}
      {source.kind === 'manual' && (batch[index].ingredients.length || batch[index].ingredient.trim()
        ? <p className={styles.support}>This meal uses your ingredients. Photos are analyzed separately.</p>
        : <MealPhotoActions single replace={false} onPhotos={pick} />)}
      {'meal' in source && (
        <MealThumbnail className={images.recipe} iconKey={source.meal.icon_key}
          hasImage={source.kind === 'recent' && source.meal.has_image !== false}
          photoId={source.kind === 'recent' ? source.meal.source_photo_id : undefined} full />
      )}
    </div>
  )
}
