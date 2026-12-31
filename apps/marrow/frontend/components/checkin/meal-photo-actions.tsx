'use client'

import { useRef, useState, type ReactNode } from 'react'
import { Camera, Images } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { MealCamera } from './meal-camera'
import styles from './meal-logging.module.css'

interface MealPhotoActionsProps {
  onPhotos: (files: File[]) => void
  single?: boolean
  suspended?: boolean
  replace?: boolean
  children?: ReactNode
}

export function MealPhotoActions({ onPhotos, single = false, replace = single, children, suspended }: MealPhotoActionsProps) {
  const camera = useRef<HTMLInputElement>(null)
  const files = useRef<HTMLInputElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)
  const [live, setLive] = useState(false)
  const [error, setError] = useState('')
  const [over, setOver] = useState(false)

  // Unmount the live preview under the chooser and require a new click to resume.
  if (suspended && live) setLive(false)

  function pick(list: FileList | File[] | null) {
    if (suspended || !list?.length) return
    const picked = Array.from(list)
    if (files.current) files.current.value = ''
    if (camera.current) camera.current.value = ''
    if (single && picked.length !== 1) {
      setError('Choose one replacement photo.')
      return
    }
    if (picked.some((file) => !file.size || !file.type.startsWith('image/') || file.type === 'image/svg+xml')) {
      setError('Choose valid image files only.')
      return
    }
    setError('')
    setLive(false)
    onPhotos(picked)
  }

  return (
    <div className={styles.media} onDragOver={(event) => {
      if (!event.dataTransfer.types.includes('Files')) return
      event.preventDefault()
      setOver(true)
    }} onDragLeave={(event) => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setOver(false)
    }} onDrop={(event) => {
      event.preventDefault()
      setOver(false)
      if (!event.currentTarget.closest('fieldset:disabled')) pick(event.dataTransfer.files)
    }}>
      <input hidden ref={camera} aria-label="Take a meal photo" type="file" capture="environment"
        accept="image/*" onChange={(event) => pick(event.currentTarget.files)} />
      <input hidden ref={files} aria-label="Choose meal photos" type="file" multiple={!single}
        accept="image/*" onChange={(event) => pick(event.currentTarget.files)} />
      {live && !suspended ? <MealCamera onCancel={() => {
        setLive(false)
        requestAnimationFrame(() => trigger.current?.focus())
      }} onUpload={() => files.current?.click()} onChoose={(photo) => pick([photo])} /> :
        <div className={styles.options} role="group" aria-label="Meal options">
          <Button ref={trigger} type="button" variant="ghost" onClick={() => {
            setError('')
            if (!navigator.mediaDevices?.getUserMedia || window.matchMedia('(pointer: coarse)').matches) {
              camera.current?.click()
            } else setLive(true)
          }}>
            <Camera />Camera
          </Button>
          <Button type="button" variant="ghost" onClick={() => files.current?.click()}>
            <Images />{replace ? 'Replace' : 'Upload'}
          </Button>
          {children}
        </div>}
      {over && <div className={styles.drop}>{single ? 'Drop a photo here' : 'Drop photos here'}</div>}
      {error && <p role="alert" className={styles.error}>{error}</p>}
    </div>
  )
}
