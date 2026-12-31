'use client'

/**
 * /customize/reorder — Reorder & visibility client.
 *
 * Loaded via next/dynamic({ ssr: false }) from page.tsx because the entire
 * surface reads per-user localStorage. Skipping SSR sidesteps hydration drift
 * and lets us use a plain useState lazy initializer to read on mount.
 *
 * Lifted from the inline reorder mode that used to live in checkin-board.tsx.
 * Uses the same localStorage helpers (ht.cards-v2.order, ht.cards-v2.hidden)
 * and the same dnd-kit wiring (verticalListSortingStrategy — single-column list).
 */

import { useState } from 'react'
import { Button } from '@f0rge/ui'
import { toast } from 'sonner'
import Link from 'next/link'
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
} from '@dnd-kit/core'
import {
  SortableContext,
  sortableKeyboardCoordinates,
  arrayMove,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable'
import { Activity, Apple, BookOpen, Heart, Moon, Pill, Zap } from 'lucide-react'
import { useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import {
  DEFAULT_CARD_ORDER,
  loadCardOrder,
  saveCardOrder,
  loadHiddenCards,
  saveHiddenCards,
  resetCardOrder,
  resetHiddenCards,
  type CardId,
} from '@/lib/checkin/card-order'
import { ReorderTile, type CardMeta } from '@/components/checkin/cards/reorder-tile'
import { TierBanner } from '@/components/customize/tier-banner'
import { CustomizeDetail } from '@/components/customize/customize-detail'

// Defined at module scope to satisfy react-hooks/static-components rule.
const CARD_META: Record<CardId, CardMeta> = {
  food:        { id: 'food',        icon: <Apple className="size-4" />,    label: 'Food & drinks' },
  wellbeing:   { id: 'wellbeing',   icon: <Moon className="size-4" />,     label: 'Wellbeing' },
  gut:         { id: 'gut',         icon: <Activity className="size-4" />, label: 'Gut' },
  supplements: { id: 'supplements', icon: <Pill className="size-4" />,     label: 'Supplements' },
  medications: { id: 'medications', icon: <Pill className="size-4" />,     label: 'Medications' },
  symptoms:    { id: 'symptoms',    icon: <Zap className="size-4" />,      label: 'Symptoms' },
  trackers:    { id: 'trackers',    icon: <Heart className="size-4" />,    label: 'Trackers' },
  notes:       { id: 'notes',       icon: <BookOpen className="size-4" />, label: 'Notes' },
}

// ── SortableReorderRow ────────────────────────────────────────────────────────

interface SortableReorderRowProps {
  id: CardId
  index: number
  total: number
  isHidden: boolean
  onMoveUp: () => void
  onMoveDown: () => void
  onToggleHidden: () => void
}

function SortableReorderRow({
  id,
  index,
  total,
  isHidden,
  onMoveUp,
  onMoveDown,
  onToggleHidden,
}: SortableReorderRowProps) {
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id })

  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  }

  return (
    <div ref={setNodeRef} style={style} className={isDragging ? 'customize-item opacity-30' : 'customize-item'}>
      <ReorderTile
        meta={CARD_META[id]}
        dragListeners={listeners}
        dragAttributes={attributes}
        isDragging={isDragging}
        isFirst={index === 0}
        isLast={index === total - 1}
        onMoveUp={onMoveUp}
        onMoveDown={onMoveDown}
        isHidden={isHidden}
        onToggleHidden={onToggleHidden}
      />
    </div>
  )
}

// ── Page ─────────────────────────────────────────────────────────────────────

export default function ReorderClient() {
  // Component is only mounted on the client (parent uses next/dynamic ssr:false),
  // so reading localStorage in the lazy initializer is safe and synchronous.
  const [cardOrder, setCardOrder] = useState<CardId[]>(loadCardOrder)
  const [hiddenCards, setHiddenCards] = useState<CardId[]>(loadHiddenCards)
  const [activeId, setActiveId] = useState<CardId | null>(null)

  // ── dnd-kit sensors ───────────────────────────────────────────────────────
  const sensors = useSensors(
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
    useSensor(PointerSensor, {
      activationConstraint: { distance: 4 },
    }),
    useSensor(TouchSensor, {
      activationConstraint: { delay: 150, tolerance: 8 },
    }),
  )

  const [beforeReset, setBeforeReset] = useState<{ order: CardId[], hidden: CardId[] } | null>(null)

  function persist(change: () => void) {
    try {
      change()
      setBeforeReset(null)
    } catch (error) {
      if (!(error instanceof Error)) throw error
      toast.error('Could not save your preference on this device.')
    }
    setCardOrder(loadCardOrder())
    setHiddenCards(loadHiddenCards())
  }

  function move(from: number, to: number) {
    if (from < 0 || to < 0 || to >= cardOrder.length || from === to) return
    persist(() => saveCardOrder(arrayMove(cardOrder, from, to)))
  }

  function handleDragEnd(event: DragEndEvent) {
    setActiveId(null)
    if (!event.over) return
    move(cardOrder.indexOf(event.active.id as CardId), cardOrder.indexOf(event.over.id as CardId))
  }

  function toggleHidden(id: CardId) {
    persist(() => saveHiddenCards(hiddenCards.includes(id)
      ? hiddenCards.filter((section) => section !== id)
      : [...hiddenCards, id],
    ))
  }

  function reset() {
    if (beforeReset) {
      persist(() => {
        saveCardOrder(beforeReset.order)
        saveHiddenCards(beforeReset.hidden)
      })
    } else {
      persist(() => {
        resetCardOrder()
        resetHiddenCards()
      })
      setBeforeReset({ order: cardOrder, hidden: hiddenCards })
    }
  }

  const atDefault = hiddenCards.length === 0 && cardOrder.every((id, i) => DEFAULT_CARD_ORDER[i] === id)
  const allSectionsHidden =
    cardOrder.length > 0 && cardOrder.every((id) => hiddenCards.includes(id))

  return (
    <CustomizeDetail page="reorder">

      <TierBanner tier="core">
        Drag or use the arrows to reorder. Select the eye to show or hide a section.
        Changes save automatically on this device.
      </TierBanner>

      {allSectionsHidden ? (
        <div
          role="status"
          className="mb-4 rounded-xl border border-dashed border-border bg-muted/30 px-4 py-6 text-center"
        >
          <p className="text-sm font-medium text-foreground">All sections are hidden</p>
          <p className="mt-1 text-xs leading-snug text-muted-foreground">
            Show at least one section to enter data on Today.
          </p>
        </div>
      ) : null}

      {/* Sortable list */}
      <DndContext
        sensors={sensors}
        collisionDetection={closestCenter}
        onDragStart={(event) => setActiveId(event.active.id as CardId)}
        onDragEnd={handleDragEnd}
        onDragCancel={() => setActiveId(null)}
      >
        <SortableContext items={cardOrder} strategy={verticalListSortingStrategy}>
          <div className="customize-order">
            {cardOrder.map((id, index) => (
              <SortableReorderRow
                key={id}
                id={id}
                index={index}
                total={cardOrder.length}
                isHidden={hiddenCards.includes(id)}
                onMoveUp={() => move(index, index - 1)}
                onMoveDown={() => move(index, index + 1)}
                onToggleHidden={() => toggleHidden(id)}
              />
            ))}
          </div>
        </SortableContext>

        {/* DragOverlay — uniform tile, no width capture needed (single-column list) */}
        <DragOverlay>
          {activeId !== null ? (
            <ReorderTile
              meta={CARD_META[activeId]}
              dragListeners={undefined}
              isDragging={true}
              isFirst={false}
              isLast={false}
              onMoveUp={() => {}}
              onMoveDown={() => {}}
            />
          ) : null}
        </DragOverlay>
      </DndContext>
      <div className="customize-actions">
        <Button type="button" variant="ghost" onClick={reset} disabled={atDefault && !beforeReset}>
          {beforeReset ? 'Undo reset' : 'Reset order and visibility'}
        </Button>
        <Link href="/checkin" className="customize-primary">View check-in</Link>
      </div>
    </CustomizeDetail>
  )
}
