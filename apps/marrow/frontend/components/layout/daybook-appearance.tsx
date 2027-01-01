'use client'

import { Check } from 'lucide-react'
import { useTheme } from 'next-themes'
import { Button } from '@f0rge/ui'
import { textures, textureImage, usePresentation } from './daybook-preferences'

export function DaybookAppearance() {
  const { theme, setTheme } = useTheme()
  const { texture, reduced, configure } = usePresentation()
  return (
    <div className="daybook-appearance">
      <h2>Display</h2>
      <fieldset>
        <legend>Theme</legend>
        <div className="appearance-theme">
          {['Light', 'Dark', 'System'].map((name) => (
            <Button
              type="button"
              variant="ghost"
              key={name}
              aria-pressed={theme === name.toLowerCase()}
              onClick={() => setTheme(name.toLowerCase())}
            >
              {name}
            </Button>
          ))}
        </div>
      </fieldset>
      <Button
        type="button"
        variant="ghost"
        className="motion-choice"
        role="switch"
        aria-checked={reduced}
        onClick={() => configure({ reduced: !reduced })}
      >
        Reduce motion <span aria-hidden />
      </Button>
      <h2>Texture</h2>
      <div className="appearance-textures" role="group" aria-label="Date panel texture">
        {textures.map((name, i) => (
          <Button
            type="button"
            variant="ghost"
            key={name}
            aria-pressed={i === texture}
            onClick={() => configure({ texture: i })}
          >
            <span style={{ backgroundImage: textureImage(i) }}>
              {i === texture && <Check size={18} aria-hidden />}
            </span>
            {name}
          </Button>
        ))}
      </div>
    </div>
  )
}
