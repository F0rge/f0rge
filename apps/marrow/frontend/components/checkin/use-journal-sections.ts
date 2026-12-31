import { useEffect, useState } from 'react'
import { LG_DESKTOP_QUERY, useMediaQuery } from '@f0rge/ui'
import {
  DEFAULT_CARD_ORDER,
  loadCardOrder,
  loadHiddenCards,
  loadCollapsedCards,
  saveCollapsedCards,
  toggleCollapsedCard,
  type CardId,
  type CollapseId,
} from '@/lib/checkin/card-order'

export function useJournalSections() {
  const [cardOrder, setCardOrder] = useState<readonly CardId[]>(DEFAULT_CARD_ORDER)
  const [hiddenCards, setHiddenCards] = useState<CardId[]>([])
  const [collapsedCards, setCollapsedCards] = useState<CollapseId[]>([])
  const desktop = useMediaQuery(LG_DESKTOP_QUERY)

  useEffect(() => {
    function refresh() {
      setCardOrder(loadCardOrder())
      setHiddenCards(loadHiddenCards())
      setCollapsedCards(loadCollapsedCards())
    }
    refresh()
    window.addEventListener('focus', refresh)
    window.addEventListener('storage', refresh)
    return () => {
      window.removeEventListener('focus', refresh)
      window.removeEventListener('storage', refresh)
    }
  }, [])

  function toggleCardCollapsed(id: CollapseId) {
    const next = toggleCollapsedCard(collapsedCards, id)
    setCollapsedCards(next)
    saveCollapsedCards(next)
  }

  return {
    visible: cardOrder.filter((id) => !hiddenCards.includes(id)),
    isCardCollapsed: (id: CollapseId) => !desktop && collapsedCards.includes(id),
    toggleCardCollapsed,
  }
}
