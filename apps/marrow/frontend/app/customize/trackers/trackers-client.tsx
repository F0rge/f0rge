'use client'

/**
 * /customize/trackers — full client UI for managing custom trackers.
 *
 * Loaded via next/dynamic({ ssr: false }) from page.tsx.
 * Seeded trackers (is_seed: true) are excluded from both active and archived lists.
 */

import { useState, useCallback } from 'react'
import {
  DndContext,
  DragOverlay,
  closestCenter,
  PointerSensor,
  KeyboardSensor,
  TouchSensor,
  useSensor,
  useSensors,
  type DragEndEvent,
  type DragStartEvent,
} from '@dnd-kit/core'
import {
  SortableContext,
  sortableKeyboardCoordinates,
  arrayMove,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable'
import { toast } from 'sonner'
import { Button, FetchError } from '@f0rge/ui'
import { TierBanner } from '@/components/customize/tier-banner'
import { TrackerFormModal } from '@/components/customize/tracker-form-modal'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import {
  SortableTrackerRow,
  GhostRow,
} from '@/components/customize/sortable-tracker-row'
import { ArchivedTrackersList } from '@/components/customize/archived-trackers-list'
import { useTrackers, useUpdateTracker, useReorderTrackers } from '@/lib/api/hooks'
import type { Tracker } from '@/lib/api/types'

export default function TrackersClient() {
  const { data: allTrackers = [], isLoading, isError, refetch } = useTrackers(true)
  const updateTracker = useUpdateTracker()
  const reorderTrackers = useReorderTrackers()

  // Exclude seeded trackers from both lists
  const active = allTrackers
    .filter((t) => !t.archived && !t.is_seed)
    .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))

  const archived = allTrackers.filter((t) => t.archived && !t.is_seed)

  // Modal state
  const [modalOpen, setModalOpen] = useState(false)
  const [editingTracker, setEditingTracker] = useState<Tracker | undefined>(undefined)

  // dnd-kit drag state (track active id + initial width so DragOverlay matches the source row)
  const [activeId, setActiveId] = useState<number | null>(null)
  const [dragOverlayWidth, setDragOverlayWidth] = useState<number | undefined>(undefined)
  const activeTracker = active.find((t) => t.id === activeId) ?? null

  const sensors = useSensors(
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 150, tolerance: 8 } }),
  )

  const handleDragStart = useCallback((event: DragStartEvent) => {
    setActiveId(event.active.id as number)
    // Capture the source row's rendered width so the overlay doesn't collapse
    // when it renders outside the parent list (see dnd_kit_grid_drag_reorder.md).
    const rect = event.active.rect.current.initial
    setDragOverlayWidth(rect ? rect.width : undefined)
  }, [])

  function handleDragEnd(event: DragEndEvent) {
    setActiveId(null)
    const { active, over } = event
    if (!over || active.id === over.id) return

    const activeList = allTrackers
      .filter((t) => !t.archived && !t.is_seed)
      .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))

    const oldIdx = activeList.findIndex((t) => t.id === active.id)
    const newIdx = activeList.findIndex((t) => t.id === over.id)
    if (oldIdx === -1 || newIdx === -1) return

    const reordered = arrayMove(activeList, oldIdx, newIdx)
    reorderTrackers.mutate(
      reordered.map((t) => t.id),
      { onError: () => toast.error('Failed to reorder trackers') },
    )
  }

  const handleDragCancel = useCallback(() => {
    setActiveId(null)
  }, [])

  function handleOpenCreate() {
    setEditingTracker(undefined)
    setModalOpen(true)
  }

  function handleEdit(tracker: Tracker) {
    setEditingTracker(tracker)
    setModalOpen(true)
  }

  function handleArchive(tracker: Tracker) {
    updateTracker.mutate(
      { id: tracker.id, data: { archived: true } },
      { onError: () => toast.error(`Failed to archive "${tracker.name}"`) },
    )
  }

  function handleRestore(tracker: Tracker) {
    updateTracker.mutate(
      { id: tracker.id, data: { archived: false } },
      { onError: () => toast.error(`Failed to restore "${tracker.name}"`) },
    )
  }

  return (
    <CustomizeDetail page="trackers" section="trackers" actions={<Button onClick={handleOpenCreate}>New tracker</Button>}>

      <TierBanner tier="custom">
        Drag to set the order on your check-in. Archive a tracker to keep its history and hide it from new entries.
      </TierBanner>

      {isError ? (
        <FetchError message="Could not load trackers." onRetry={() => refetch()} />
      ) : isLoading ? (
        <div className="h-16 animate-pulse rounded-lg bg-muted" />
      ) : active.length === 0 ? (
        <p className="py-6 text-sm text-muted-foreground">No custom trackers yet.</p>
      ) : (
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          onDragStart={handleDragStart}
          onDragEnd={handleDragEnd}
          onDragCancel={handleDragCancel}
        >
          <SortableContext
            items={active.map((t) => t.id)}
            strategy={verticalListSortingStrategy}
          >
            <div>
              {active.map((tracker) => (
                <SortableTrackerRow
                  key={tracker.id}
                  tracker={tracker}
                  onEdit={handleEdit}
                  onArchive={handleArchive}
                />
              ))}
            </div>
          </SortableContext>

          <DragOverlay>
            {activeTracker !== null ? (
              <div style={{ width: dragOverlayWidth }}>
                <GhostRow tracker={activeTracker} />
              </div>
            ) : null}
          </DragOverlay>
        </DndContext>
      )}

      <ArchivedTrackersList archived={archived} onRestore={handleRestore} />

      {/* Reopen from the saved values after cancelling an edit. */}
      {modalOpen && <TrackerFormModal
        key={editingTracker?.id ?? 'new'}
        open={modalOpen}
        onOpenChange={setModalOpen}
        tracker={editingTracker}
        trackerCount={active.length}
      />}
    </CustomizeDetail>
  )
}
