'use client'

import { useState } from 'react'
import { Button, Input } from '@f0rge/ui'
import { Pencil, X } from 'lucide-react'
import { useMealIngredientSearch } from './meal-ingredient-search'
import { useFocusScrollIntoView } from '@/hooks/keyboard-viewport'
import { MAX_MEAL_INGREDIENTS, type MealDraft } from './meal-draft'
import styles from './meal-logging.module.css'

interface MealIngredientsProps {
  draft: MealDraft
  update: (patch: Partial<MealDraft>) => void
  error?: string
}

export function MealIngredients({ draft, update, error }: MealIngredientsProps) {
  const { ingredient, ingredients } = draft
  const [editing, setEditing] = useState<number | null>(null)
  const onFocus = useFocusScrollIntoView()
  const catalog = useMealIngredientSearch(ingredient, 6)
  const duplicate = (name: string) => ingredients.some((other, index) =>
    editing !== index && other.toLowerCase() === name.trim().toLowerCase())
  const message = duplicate(ingredient) ? 'This ingredient is already on the meal.' : error

  function apply(name: string) {
    if (!name.trim() || duplicate(name)) return
    const next = [...ingredients]
    next[editing ?? ingredients.length] = name.trim()
    update({ ingredients: next, ingredient: '' })
    setEditing(null)
    document.getElementById('meal-ingredient')?.focus()
  }

  return (
    <div className="grid min-w-0 gap-2">
      <strong>Ingredients</strong>
      {ingredients.map((name, index) => (
        <div key={index} className={styles.flex}>
          <Button type="button" className={styles.row} variant="ghost" style={{ flex: 1 }}
            aria-label={`Edit ingredient ${name}`} onClick={() => {
              setEditing(index)
              update({ ingredient: name })
              requestAnimationFrame(() => document.getElementById('meal-ingredient')?.focus())
            }}>
            <span className="flex-1 break-words">{name}</span><Pencil className="size-4" />
          </Button>
          <Button type="button" variant="ghost" size="icon-lg" aria-label={`Remove ingredient ${name}`}
            onClick={() => {
              if (editing === index) setEditing(null)
              else if (editing !== null && index < editing) setEditing(editing - 1)
              update({ ingredients: ingredients.filter((_, n) => n !== index), ingredient: editing === index ? '' : ingredient })
            }}><X /></Button>
        </div>
      ))}
      {(ingredients.length < MAX_MEAL_INGREDIENTS || editing !== null) && (
        <div className={styles.flex}>
          <Input type="text" id="meal-ingredient" aria-label="Ingredient name" value={ingredient}
            autoComplete="off" maxLength={200} placeholder="Search or type an ingredient"
            aria-invalid={!!message} aria-describedby={message ? 'meal-ingredient-error' : undefined}
            onChange={(e) => update({ ingredient: e.currentTarget.value })} onFocus={onFocus}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && !e.nativeEvent.isComposing) { e.preventDefault(); apply(ingredient) }
              if (e.key === 'Escape' && (ingredient || editing !== null)) {
                e.stopPropagation()
                e.preventDefault()
                update({ ingredient: '' })
                setEditing(null)
              }
            }} />
          <Button type="button" variant="ghost" className={styles.subtle}
            disabled={!ingredient.trim() || duplicate(ingredient)} onClick={() => apply(ingredient)}>
            {editing === null ? 'Add' : 'Update'}
          </Button>
        </div>
      )}
      {editing !== null && <Button variant="ghost" type="button" className={styles.link}
        onClick={() => { setEditing(null); update({ ingredient: '' }) }}>Cancel edit</Button>}
      {message && <p className={styles.error} role="alert" id="meal-ingredient-error" tabIndex={-1}>{message}</p>}
      {ingredient.trim().length >= 2 && (
        <div className={styles.presets}>
          {catalog.isError && <p className={styles.support}>Suggestions are unavailable. You can still add the ingredient.</p>}
          {catalog.data.filter((item) => !duplicate(item.canonical_name)).map((item) => (
            <Button type="button" key={item.id} variant="ghost" onClick={() => apply(item.canonical_name)}>
              {item.canonical_name}
            </Button>
          ))}
        </div>
      )}
    </div>
  )
}
