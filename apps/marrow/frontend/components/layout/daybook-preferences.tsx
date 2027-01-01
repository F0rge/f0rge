'use client'

import { createContext, useContext, useEffect, useState, type ReactNode } from 'react'

export const textures = [
  'Clean',
  'Grain',
  'Dither',
  'Halftone',
  'Smoke',
  'Ribbed glass',
  'Silk',
  'Pixel',
  'Liquid metal',
  'Thread',
] as const
const files = ['clean', 'grain', 'dither', 'halftone', 'smoke', 'ribbed', 'silk', 'pixel', 'metal', 'thread']
export const textureImage = (index: number) => 'url(/textures/' + (files[index] ?? 'pixel') + '.webp)'
const key = 'marrow.presentation'
const defaults = { texture: 7, reduced: false }
type Preferences = typeof defaults
const Context = createContext<Preferences & { configure: (patch: Partial<Preferences>) => void }>({
  ...defaults,
  configure: () => {},
})
export const usePresentation = () => useContext(Context)

function readPreferences() {
  try {
    const saved = JSON.parse(localStorage.getItem(key) || '{}')
    return {
      texture:
        Number.isInteger(saved.texture) && textures[saved.texture as number]
          ? (saved.texture as number)
          : defaults.texture,
      reduced: saved.reduced === true,
    }
  } catch {
    return defaults
  }
}

/** Only device appearance is stored here. Journal data always stays in the API. */
export function DaybookPreferences({ children }: { children: ReactNode }) {
  const [values, setValues] = useState(defaults)
  useEffect(() => {
    function refresh() {
      setValues(readPreferences())
    }
    refresh()
    window.addEventListener('storage', refresh)
    return () => window.removeEventListener('storage', refresh)
  }, [])
  useEffect(() => {
    document.documentElement.dataset.motion = values.reduced ? 'reduce' : 'system'
  }, [values.reduced])
  function configure(patch: Partial<Preferences>) {
    const next = { ...values, ...patch }
    setValues(next)
    try {
      localStorage.setItem(key, JSON.stringify(next))
    } catch {
      /* The in-memory preference still works when storage is disabled. */
    }
  }
  return <Context.Provider value={{ ...values, configure }}>{children}</Context.Provider>
}
