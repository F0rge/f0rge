'use client'

import { useRef, type HTMLAttributes } from 'react'

// Allow vertical page scrolling. A horizontal drag changes photos without also zooming.
export function useMealPhotoGestures(
  navigate: (offset: number) => void,
  zoom: () => void,
  dismiss?: () => void,
): HTMLAttributes<HTMLElement> {
  const origin = useRef<{ x: number; y: number } | null>(null)
  const moved = useRef(false)

  return {
    onKeyDown(event) {
      if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return
      event.preventDefault()
      navigate(event.key === 'ArrowRight' ? 1 : -1)
    },
    onPointerDown(event) {
      if (event.button !== 0 || !event.isPrimary) return
      moved.current = false
      origin.current = { x: event.clientX, y: event.clientY }
      event.currentTarget.setPointerCapture(event.pointerId)
    },
    onPointerCancel() { origin.current = null },
    onPointerUp(event) {
      if (!origin.current) return
      const dx = event.clientX - origin.current.x
      const dy = event.clientY - origin.current.y
      origin.current = null
      moved.current = Math.abs(dx) > 42 || Math.abs(dy) > 80
      if (Math.abs(dx) > 42 && Math.abs(dx) > Math.abs(dy) * 1.5) navigate(dx < 0 ? 1 : -1)
      else if (dy > 100 && Math.abs(dx) < dy / 2) dismiss?.()
    },
    onClick(event) {
      if (!moved.current || event.detail === 0) zoom()
      moved.current = false
    },
  }
}
