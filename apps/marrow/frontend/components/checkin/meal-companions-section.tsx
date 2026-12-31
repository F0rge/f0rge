'use client'

import { useMemo, useState } from 'react'
import { TagPeoplePicker, type RecentTagHandle } from '@/components/checkin/tag-people-picker'
import { ChevronDown } from 'lucide-react'
import styles from './meal-logging.module.css'
import { useAddPhotoTags, usePhotoTags } from '@/lib/api/hooks/photos'
import {
  useCancelMealTag,
  useConnections,
  useGroups,
  useMealTags,
} from '@/lib/api/hooks/social'
import { getErrorDetail } from '@f0rge/ui/api'
import { toast } from 'sonner'
import type { Photo } from '@/lib/api/types'

interface MealCompanionsSectionProps {
  photo: Photo
  /** Compact row for meal card thumbnails; full editor in photo overlay. */
  variant?: 'compact' | 'editor'
  hasUnsavedChanges?: boolean
}

function formatWithLine(handles: string[]): string {
  if (handles.length === 0) return ''
  if (handles.length === 1) return `@${handles[0]}`
  if (handles.length === 2) return `@${handles[0]} and @${handles[1]}`
  return `@${handles.slice(0, -1).join(', @')}, and @${handles[handles.length - 1]}`
}

export function MealCompanionsSection({ photo, variant = 'editor', hasUnsavedChanges }: MealCompanionsSectionProps) {
  const isSharedCopy = photo.source_photo_id != null || Boolean(photo.tagged_by_handle)
  const tags = usePhotoTags(photo.id, !isSharedCopy)
  const connections = useConnections()
  const groups = useGroups()
  const mealTags = useMealTags()
  const addTags = useAddPhotoTags()
  const cancelTag = useCancelMealTag()
  const [busyHandle, setBusyHandle] = useState<string | null>(null)
  const [busyGroupId, setBusyGroupId] = useState<string | null>(null)

  const taggedHandles = useMemo(() => {
    const fromApi = tags.data?.tags.map((t) => t.user.handle).filter(Boolean) ?? []
    const fromEntry = photo.tagged_with_handles ?? []
    return tags.data ? fromApi : fromEntry
  }, [photo.tagged_with_handles, tags.data])

  const acceptedConnections = connections.data?.accepted ?? []

  const availableGroups = useMemo(
    () => (groups.data ?? []).filter((g) => g.my_status === 'joined'),
    [groups.data],
  )

  const recentHandles = useMemo((): RecentTagHandle[] => {
    const seen = new Set<string>()
    const recent: RecentTagHandle[] = []
    for (const tag of mealTags.data?.outgoing ?? []) {
      const handle = tag.tagged_user.handle
      if (!handle || seen.has(handle)) continue
      seen.add(handle)
      recent.push({
        handle,
        avatar_default_index: tag.tagged_user.avatar_default_index,
        display_name: tag.tagged_user.display_name,
      })
      if (recent.length >= 8) break
    }
    return recent
  }, [mealTags.data?.outgoing])

  const canTag =
    !isSharedCopy &&
    (acceptedConnections.length > 0 || availableGroups.length > 0)

  if (variant === 'compact') {
    if (taggedHandles.length === 0 && !photo.tagged_by_handle) return null
    return (
      <p className="mt-0.5 truncate text-xs text-muted-foreground">
        {photo.tagged_by_handle ? (
          <>from @{photo.tagged_by_handle}</>
        ) : (
          <>With {formatWithLine(taggedHandles)}</>
        )}
      </p>
    )
  }

  const onAddHandle = async (handle: string) => {
    setBusyHandle(handle)
    try {
      await addTags.mutateAsync({ photoId: photo.id, handles: [handle] })
    } catch (err) {
      toast.error(getErrorDetail(err, 'Could not tag person'))
    } finally {
      setBusyHandle(null)
    }
  }

  const onAddGroup = async (groupId: string) => {
    setBusyGroupId(groupId)
    try {
      await addTags.mutateAsync({ photoId: photo.id, handles: [], groupIds: [groupId] })
      toast.success('Group tagged')
    } catch (err) {
      toast.error(getErrorDetail(err, 'Could not tag group'))
    } finally {
      setBusyGroupId(null)
    }
  }

  const onRemoveTag = async (tagId: string) => {
    try {
      await cancelTag.mutateAsync(tagId)
    } catch (err) {
      toast.error(getErrorDetail(err, 'Could not remove tag'))
    }
  }

  const taggedTags = tags.data?.tags ?? []
  const isBusy = addTags.isPending || cancelTag.isPending

  if (isSharedCopy) {
    return photo.tagged_by_handle && <p className={styles.support}>Tagged by @{photo.tagged_by_handle}</p>
  }
  if (!canTag) return taggedHandles.length ? <p className={styles.support}>With {formatWithLine(taggedHandles)}</p> : null

  return (
    <details className={styles.disclosure}>
      <summary>With <small>{formatWithLine(taggedHandles) || 'Tag people'}</small><ChevronDown size={16} /></summary>
      <div className={styles.group}>
        <p className={styles.support}>{hasUnsavedChanges
          ? 'Save changes before tagging anyone.'
          : 'Tagging shares this meal with the selected people.'}</p>
        <TagPeoplePicker
          mode="remote"
          connections={acceptedConnections}
          groups={availableGroups}
          recentHandles={recentHandles}
          taggedTags={taggedTags}
          onAddHandle={(handle) => void onAddHandle(handle)}
          onRemoveTag={(tagId) => void onRemoveTag(tagId)}
          onAddGroup={(groupId) => void onAddGroup(groupId)}
          disabled={hasUnsavedChanges || isBusy || tags.isPending || tags.isError}
          busyHandle={busyHandle}
          busyGroupId={busyGroupId}
        />
        {tags.isError && <p role="alert" className={styles.error}>Couldn’t load the people tagged on this meal.</p>}
      </div>
    </details>
  )
}
