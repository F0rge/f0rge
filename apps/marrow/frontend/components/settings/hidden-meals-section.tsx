'use client'

import { useState } from 'react'
import { Loader2 } from 'lucide-react'
import { toast } from 'sonner'
import { Button, FetchError } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { mealStamp } from '@/components/profile/meal-tiles'
import { MealIconThumb, photoHasImage, photoThumbSrc } from '@/components/checkin/meal-icon-thumb'
import { useUpdatePhotoVisibility } from '@/lib/api/hooks/entries'
import { PHOTO_LIST_PAGE_SIZE, usePhotos } from '@/lib/api/hooks/photos'
import { SettingsNext, SettingsSection } from './settings-section'

export function HiddenMealsSection() {
  return (
    <SettingsSection>
      <p>Restore individual meals to your profile. Your diet tag rule still applies.</p>
      <ProfileMeals hidden />
      <SettingsNext href="/settings?panel=visibility">Profile visibility</SettingsNext>
    </SettingsSection>
  )
}

export function ProfileMeals({ hidden = false }: { hidden?: boolean }) {
  const [limit, setLimit] = useState(5)
  const photos = usePhotos('all', {
    visibility: hidden ? 'hidden' : 'visible',
    limit: limit < PHOTO_LIST_PAGE_SIZE ? limit + 1 : undefined,
  })
  const updateVisibility = useUpdatePhotoVisibility()

  const toggle = async (photoId: number) => {
    try {
      await updateVisibility.mutateAsync({ photoId, hidden: !hidden })
      toast.success(hidden ? 'Manual hide removed. Your tag rule still applies.' : 'Meal hidden from your profile')
    } catch (err) {
      handleMutationError(err, 'Could not change meal visibility')
    }
  }

  const items = photos.data ?? []

  return (
    <>
      {photos.isLoading ? (
        <div className="flex items-center justify-center py-4 text-muted-foreground">
          <Loader2 className="size-4 animate-spin" />
        </div>
      ) : photos.isError ? (
        <FetchError message="Could not load meals." onRetry={() => photos.refetch()} />
      ) : items.length === 0 ? (
        <p className="text-sm text-muted-foreground">{hidden ? 'No hidden meals.' : 'No meals to show.'}</p>
      ) : (
        <ul className="divide-y divide-border">
          {items.slice(0, limit).map((photo) => {
            // `||` on purpose: a cleared label is '' and must fall through.
            const name = photo.label || photo.dish_name || 'Meal'
            const when = mealStamp(photo)
            return (
              <li key={photo.id} className="flex items-center gap-3 py-2.5">
                {photoHasImage(photo) ? (
                  // eslint-disable-next-line @next/next/no-img-element
                  <img
                    src={photoThumbSrc(photo.id)}
                    alt={name}
                    className="size-12 shrink-0 rounded-lg bg-muted object-cover ring-1 ring-foreground/10"
                  />
                ) : (
                  <MealIconThumb
                    iconKey={photo.icon_key ?? 'bowl'}
                    size="md"
                    className="size-12 shrink-0 rounded-lg"
                  />
                )}
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">{name}</p>
                  {when && <p className="text-xs text-muted-foreground">{when}</p>}
                </div>
                <Button
                  variant="outline"
                  size="sm"
                  aria-label={`${hidden ? 'Unhide' : 'Hide'} ${name} ${when}`}
                  onClick={() => void toggle(photo.id)}
                  disabled={updateVisibility.isPending}
                >
                  {hidden ? 'Unhide' : 'Hide'}
                </Button>
              </li>
            )
          })}
        </ul>
      )}
      {items.length > limit && (
        <Button type="button" variant="outline" onClick={() => setLimit(limit + 10)}>Show more</Button>
      )}
    </>
  )
}
