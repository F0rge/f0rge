'use client'

import { useSearchParams } from 'next/navigation'
import Link from 'next/link'
import { ChevronRight } from 'lucide-react'
import { FetchError } from '@f0rge/ui'
import { usePhotos } from '@/lib/api/hooks'
import { MealGrid } from './meal-grid'

export function MealGrids() {
  const tagged = useSearchParams().get('meals') === 'tagged'
  const scope = tagged ? 'tagged' : 'all'
  const photos = usePhotos(scope)
  return (
    <section className="personal-meals">
      <div className="flex items-center justify-between gap-3">
        <h2>{tagged ? 'Shared with me' : 'Meals on your profile'}</h2>
        <Link className="personal-link" href="/settings?panel=visibility">
          Visibility <ChevronRight size={14} aria-hidden />
        </Link>
      </div>
      {photos.isError ? (
        <FetchError message="Could not load your meals." onRetry={() => photos.refetch()} />
      ) : photos.isLoading ? (
        <div className="personal-grid" role="status" aria-label="Loading meals">
          {[1, 2, 3].map((id) => <div key={id} className="personal-thumb animate-pulse" />)}
        </div>
      ) : (
        <MealGrid key={scope} photos={photos.data ?? []} tagged={tagged} />
      )}
      <Link href={tagged ? '/profile' : '/profile?meals=tagged'} className="personal-link">
        {tagged ? 'My meals' : 'Shared with me'} <ChevronRight size={14} aria-hidden />
      </Link>
    </section>
  )
}
