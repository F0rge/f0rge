'use client'

/**
 * /customize/symptoms — full client UI for managing custom symptoms.
 *
 * Loaded via next/dynamic({ ssr: false }) from page.tsx.
 * All symptoms are user-created (no is_seed concept).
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
import { SymptomFormModal } from '@/components/customize/symptom-form-modal'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import {
  SortableSymptomRow,
  GhostRow,
} from '@/components/customize/sortable-symptom-row'
import { ArchivedSymptomsList } from '@/components/customize/archived-symptoms-list'
import {
  useSymptomCatalog,
  useUpdateSymptomCatalogItem,
  useReorderSymptomCatalog,
} from '@/lib/api/hooks'
import type { SymptomCatalogItem } from '@/lib/api/types'

export default function SymptomsClient() {
  const { data: allSymptoms = [], isLoading, isError, refetch } = useSymptomCatalog(true)
  const updateSymptom = useUpdateSymptomCatalogItem()
  const reorderSymptoms = useReorderSymptomCatalog()

  const active = allSymptoms
    .filter((s) => !s.archived)
    .sort((a, b) => a.sort_order - b.sort_order)

  const archived = allSymptoms.filter((s) => s.archived)

  // Modal state
  const [modalOpen, setModalOpen] = useState(false)
  const [editingSymptom, setEditingSymptom] = useState<SymptomCatalogItem | undefined>(undefined)

  // dnd-kit drag state
  const [activeId, setActiveId] = useState<string | null>(null)
  const [dragOverlayWidth, setDragOverlayWidth] = useState<number | undefined>(undefined)
  const activeSymptom = active.find((s) => s.key === activeId) ?? null

  const sensors = useSensors(
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(TouchSensor, { activationConstraint: { delay: 150, tolerance: 8 } }),
  )

  const handleDragStart = useCallback((event: DragStartEvent) => {
    setActiveId(event.active.id as string)
    const rect = event.active.rect.current.initial
    setDragOverlayWidth(rect ? rect.width : undefined)
  }, [])

  function handleDragEnd(event: DragEndEvent) {
    setActiveId(null)
    const { active, over } = event
    if (!over || active.id === over.id) return

    const activeList = allSymptoms
      .filter((s) => !s.archived)
      .sort((a, b) => a.sort_order - b.sort_order)

    const oldIdx = activeList.findIndex((s) => s.key === active.id)
    const newIdx = activeList.findIndex((s) => s.key === over.id)
    if (oldIdx === -1 || newIdx === -1) return

    const reordered = arrayMove(activeList, oldIdx, newIdx)
    reorderSymptoms.mutate(
      reordered.map((s) => s.key),
      { onError: () => toast.error('Failed to reorder symptoms') },
    )
  }

  const handleDragCancel = useCallback(() => {
    setActiveId(null)
  }, [])

  function handleOpenCreate() {
    setEditingSymptom(undefined)
    setModalOpen(true)
  }

  function handleEdit(symptom: SymptomCatalogItem) {
    setEditingSymptom(symptom)
    setModalOpen(true)
  }

  function handleArchive(symptom: SymptomCatalogItem) {
    updateSymptom.mutate(
      { key: symptom.key, data: { archived: true } },
      { onError: () => toast.error(`Failed to archive "${symptom.label}"`) },
    )
  }

  function handleRestore(symptom: SymptomCatalogItem) {
    updateSymptom.mutate(
      { key: symptom.key, data: { archived: false } },
      { onError: () => toast.error(`Failed to restore "${symptom.label}"`) },
    )
  }

  return (
    <CustomizeDetail page="symptoms" section="symptoms" actions={<Button onClick={handleOpenCreate}>New symptom</Button>}>

      <TierBanner tier="custom">
        Drag to set the order on your check-in. Archive a symptom to keep its history and hide it from new entries.
      </TierBanner>

      {isError ? (
        <FetchError message="Could not load symptoms." onRetry={() => refetch()} />
      ) : isLoading ? (
        <div className="h-16 animate-pulse rounded-lg bg-muted" />
      ) : active.length === 0 ? (
        <p className="py-6 text-sm text-muted-foreground">No custom symptoms yet.</p>
      ) : (
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          onDragStart={handleDragStart}
          onDragEnd={handleDragEnd}
          onDragCancel={handleDragCancel}
        >
          <SortableContext
            items={active.map((s) => s.key)}
            strategy={verticalListSortingStrategy}
          >
            <div>
              {active.map((symptom) => (
                <SortableSymptomRow
                  key={symptom.key}
                  symptom={symptom}
                  onEdit={handleEdit}
                  onArchive={handleArchive}
                />
              ))}
            </div>
          </SortableContext>

          <DragOverlay>
            {activeSymptom !== null ? (
              <div style={{ width: dragOverlayWidth }}>
                <GhostRow symptom={activeSymptom} />
              </div>
            ) : null}
          </DragOverlay>
        </DndContext>
      )}

      <ArchivedSymptomsList archived={archived} onRestore={handleRestore} />

      {/* Reopen from the saved values after cancelling an edit. */}
      {modalOpen && <SymptomFormModal
        key={editingSymptom?.key ?? 'new'}
        open={modalOpen}
        onClose={() => setModalOpen(false)}
        symptom={editingSymptom}
      />}
    </CustomizeDetail>
  )
}
