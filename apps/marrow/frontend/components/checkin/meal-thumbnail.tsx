'use client'

import { useCallback } from 'react'
import { cn } from '@f0rge/ui'
import { mealThumbKind, useMealImageSrc } from './meal-icon-thumb'
import { MealThumbFallback } from './meal-thumb-fallback'
import styles from './meal-logging.module.css'

interface MealThumbnailProps {
  photoId?: number
  hasImage?: boolean
  iconKey?: string | null
  full?: boolean
  alt?: string
  className?: string
}

export function MealThumbnail({ photoId, hasImage, iconKey, full, alt = '', className }: MealThumbnailProps) {
  const { src, onError } = useMealImageSrc(hasImage ? photoId ?? null : null, full ? 'file' : 'thumb')
  const kind = mealThumbKind(!!hasImage, src)
  return (
    <span className={cn(styles.thumb, className)}>
      {src ? (
        // eslint-disable-next-line @next/next/no-img-element
        <img src={src} alt={alt} loading={full ? 'eager' : 'lazy'} onError={onError} />
      ) : (
        <MealThumbFallback kind={kind === 'missing' ? 'missing' : 'library'} iconKey={iconKey} size={full ? 'lg' : 'md'} />
      )}
    </span>
  )
}

interface LocalPreviewProps {
  file: File
  alt: string
}

export function LocalPreview({ file, alt }: LocalPreviewProps) {
  // Tie the URL to the image's lifetime, including replacements and closed dialogs.
  const attach = useCallback((image: HTMLImageElement | null) => {
    if (!image) return
    const url = URL.createObjectURL(file)
    image.src = url
    return () => URL.revokeObjectURL(url)
  }, [file])
  // eslint-disable-next-line @next/next/no-img-element
  return <img ref={attach} alt={alt} />
}
