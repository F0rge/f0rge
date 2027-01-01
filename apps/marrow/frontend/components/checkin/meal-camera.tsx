'use client'

import { useEffect, useRef, useState } from 'react'
import { Camera, RotateCcw } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { LocalPreview } from './meal-thumbnail'
import styles from './meal-logging.module.css'

interface MealCameraProps {
  onCancel: () => void
  onUpload: () => void
  onChoose: (file: File) => void
}

export function MealCamera({ onCancel, onUpload, onChoose }: MealCameraProps) {
  const video = useRef<HTMLVideoElement>(null)
  const [photo, setPhoto] = useState<File>()
  const [ready, setReady] = useState(false)
  const [error, setError] = useState('')
  const [taking, setTaking] = useState(false)

  useEffect(() => {
    const node = video.current
    if (!node || error || photo) return
    let cancelled = false
    let stream: MediaStream | undefined
    function stop() {
      cancelled = true
      stream?.getTracks().forEach((track) => track.stop())
      if (node) node.srcObject = null
    }
    function pause() {
      if (!document.hidden) return
      stop()
      setError('The camera paused while you were away.')
    }
    // The card stays mounted under dialogs. Release its camera when opening another task.
    function onFocus(event: FocusEvent) {
      if (!(event.target instanceof Element)) return
      const dialog = event.target.closest('[role="dialog"]')
      if (!dialog || dialog.contains(node)) return
      stop()
      setError('The camera paused while you were away.')
    }
    async function start() {
      try {
        const camera = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: { ideal: 'environment' } }, audio: false,
        })
        if (cancelled || !node) {
          camera.getTracks().forEach((track) => track.stop())
          return
        }
        stream = camera
        stream.getVideoTracks()[0]?.addEventListener('ended', () => {
          if (!cancelled) setError('The camera disconnected.')
        }, { once: true })
        node.srcObject = stream
        await node.play()
      } catch (reason) {
        if (!cancelled) setError(reason instanceof DOMException && reason.name === 'NotAllowedError'
          ? 'Camera access is blocked. Allow camera access or upload a photo.'
          : 'Couldn’t open the camera. Try again or upload a photo.')
        stop()
      }
    }
    void start()
    document.addEventListener('visibilitychange', pause)
    document.addEventListener('focusin', onFocus)
    window.addEventListener('pagehide', stop)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', pause)
      document.removeEventListener('focusin', onFocus)
      window.removeEventListener('pagehide', stop)
    }
  }, [error, photo])

  function capture() {
    const el = video.current
    if (!ready || !el || taking) return
    const canvas = document.createElement('canvas')
    canvas.width = el.videoWidth
    canvas.height = el.videoHeight
    const context = canvas.getContext('2d')
    if (!context || !canvas.width || !canvas.height) {
      setError('Couldn’t take the photo. Try again.')
      return
    }
    setTaking(true)
    context.drawImage(el, 0, 0)
    canvas.toBlob((blob) => {
      setTaking(false)
      if (!blob) setError('Couldn’t take the photo. Try again.')
      else setPhoto(new File([blob], 'meal.jpg', { type: 'image/jpeg' }))
    }, 'image/jpeg', 0.9)
  }

  return (
    <section className={styles.camera} aria-label="Meal camera" tabIndex={-1}
      ref={(node) => { if (node && !node.contains(document.activeElement) && !document.activeElement?.closest('[role="dialog"]')) node.focus() }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); onCancel() }
      }}>
      {error ? <p role="alert" className={styles.error}>{error}</p> : photo ?
        <LocalPreview file={photo} alt="Review meal photo" /> :
        <>
          <video ref={video} aria-label="Camera preview" muted playsInline autoPlay onCanPlay={() => setReady(true)} />
          {!ready && <span role="status">Waiting for the camera…</span>}
        </>}
      <div className={styles.tools}>
        <Button type="button" className={styles.link} variant="ghost" onClick={onCancel}>Cancel</Button>
        {(photo || error) && (
          <Button type="button" variant="ghost" className={styles.subtle}
            onClick={() => { setError(''); setPhoto(undefined); setReady(false) }}>
            <RotateCcw />{error ? 'Try again' : 'Retake'}
          </Button>
        )}
        {error ? <Button type="button" className={styles.primary} onClick={onUpload}>Upload photo</Button> :
          photo ? <Button type="button" className={styles.primary} onClick={() => onChoose(photo)}>Use photo</Button> :
            <Button type="button" className={styles.primary} disabled={!ready || taking} onClick={capture}>
              <Camera />Take photo
            </Button>}
      </div>
    </section>
  )
}
