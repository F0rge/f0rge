'use client'

import { useState } from 'react'
import Image from 'next/image'
import Link from 'next/link'
import { Button } from '@f0rge/ui'
import { photoHasImage, useMealThumbSrc } from '@/components/checkin/meal-icon-thumb'
import { MealThumbFallback } from '@/components/checkin/meal-thumb-fallback'
import { PhotoFocusOverlay } from '@/components/shared/food-analysis/photo-focus-overlay'
import type { Photo } from '@/lib/api/types'
import { mealCovers, mealStamp } from './meal-tiles'

function GridTile({ photo, onOpen }: { photo: Photo; onOpen: () => void }) {
  const name = photo.label || photo.dish_name || 'Meal'
  const when = mealStamp(photo)
  const { src, onError } = useMealThumbSrc(photo.id)
  return (
    <Button
      type="button"
      variant="ghost"
      className="personal-meal"
      onClick={onOpen}
      aria-label={`Open ${name} ${when}`}
    >
      <span className="personal-thumb">
        {photoHasImage(photo) && src ? (
          <Image
            src={src}
            alt=""
            fill
            unoptimized
            sizes="(max-width: 760px) 50vw, 224px"
            className="object-cover"
            onError={onError}
          />
        ) : (
          <MealThumbFallback kind={photoHasImage(photo) ? 'missing' : 'library'} iconKey={photo.icon_key} />
        )}
      </span>
      <span>
        {name}
        {when && <small>{when}</small>}
        {photo.tagged_by_handle && <small>Shared by @{photo.tagged_by_handle}</small>}
      </span>
    </Button>
  )
}

export function MealGrid({ photos, tagged }: { photos: Photo[]; tagged: boolean }) {
  const [limit, setLimit] = useState(6)
  const [repeats, setRepeats] = useState(false)
  const [focusedId, setFocusedId] = useState<number | null>(null)
  const covers = mealCovers(photos)
  const rows = repeats ? photos : covers
  const focused = photos.find((photo) => photo.id === focusedId)

  if (!photos.length) {
    return (
      <div className="space-y-3">
        <p className="text-muted-foreground">
          {tagged ? 'No meals shared with you yet.' : 'There are no visible meals.'}
        </p>
        <Link href={tagged ? '/people/connections' : '/checkin'} className="personal-link">
          {tagged ? 'Find people' : 'Log a meal'}
        </Link>
      </div>
    )
  }
  return (
    <>
      <div className="personal-grid">
        {rows.slice(0, limit).map((photo) => (
          <GridTile key={photo.id} photo={photo} onOpen={() => setFocusedId(photo.id)} />
        ))}
      </div>
      {covers.length < photos.length && (
        <Button type="button" variant="ghost" className="personal-link" aria-pressed={repeats}
          onClick={() => setRepeats(!repeats)}>
          {repeats ? 'Hide repeat meals' : 'Include repeat meals'}
        </Button>
      )}
      {rows.length > limit && (
        <Button type="button" variant="outline" className="justify-self-start" onClick={() => setLimit(limit + 6)}>
          Show more meals
        </Button>
      )}
      <PhotoFocusOverlay
        photoId={focused?.id ?? null}
        photos={focused ? photos.filter((photo) => photo.entry_id === focused.entry_id) : []}
        onClose={() => setFocusedId(null)}
        onSelectPhoto={setFocusedId}
      />
    </>
  )
}
