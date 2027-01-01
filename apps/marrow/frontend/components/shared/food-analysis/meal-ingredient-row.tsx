'use client'

import { useState } from 'react'
import { Loader2, Pencil, X } from 'lucide-react'
import { Button, Input } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { useDeleteIngredient, useUpdateIngredient } from '@/lib/api/hooks'
import type { PhotoIngredient } from '@/lib/api/types'
import { DietaryBadges } from './dietary-badges'

export function IngredientRow({
  ingredient,
  canEdit,
  onChanged,
  glutenFreeConfirmed,
  lactoseFreeConfirmed,
}: {
  ingredient: PhotoIngredient
  canEdit: boolean
  onChanged: () => void
  glutenFreeConfirmed: boolean
  lactoseFreeConfirmed: boolean
}) {
  const deleteIngredient = useDeleteIngredient()
  const updateIngredient = useUpdateIngredient()
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(ingredient.name)

  const startEdit = () => {
    setDraft(ingredient.name)
    setEditing(true)
  }

  const cancelEdit = () => {
    setEditing(false)
    setDraft(ingredient.name)
  }

  const saveEdit = async () => {
    if (updateIngredient.isPending) return
    const trimmed = draft.trim()
    if (!trimmed || trimmed === ingredient.name) {
      cancelEdit()
      return
    }
    try {
      await updateIngredient.mutateAsync({
        ingredientId: ingredient.id,
        data: { name: trimmed },
      })
      onChanged()
      setEditing(false)
    } catch (err) {
      // Keep the input open on failure so the user can retry or cancel.
      handleMutationError(err, 'Failed to update ingredient')
    }
  }

  if (editing && canEdit) {
    return (
      <div className="flex min-w-0 items-center gap-1.5 border-b border-border py-0.5">
        <Input
          type="text"
          maxLength={200}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
              e.preventDefault()
              saveEdit()
            } else if (e.key === 'Escape') {
              e.preventDefault()
              e.stopPropagation()
              cancelEdit()
            }
          }}
          onBlur={saveEdit}
          disabled={updateIngredient.isPending}
          autoFocus
          aria-label="Edit ingredient name"
          className="min-h-[44px] flex-1 rounded border border-border bg-background px-2 text-sm placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-ring disabled:opacity-50"
        />
        {updateIngredient.isPending && (
          <Loader2 className="size-4 animate-spin text-muted-foreground" />
        )}
      </div>
    )
  }

  return (
    <div className="flex min-w-0 items-center gap-1.5 border-b border-border py-0.5">
      {canEdit ? (
        <Button variant="ghost"
          type="button"
          onClick={startEdit}
          className="h-auto min-h-[44px] min-w-0 flex-1 justify-start gap-2 whitespace-normal break-words px-0 text-left text-sm text-foreground hover:underline"
          aria-label={`Edit ingredient ${ingredient.name}`}
        >
          {ingredient.name}<Pencil className="size-3 text-muted-foreground" aria-hidden />
        </Button>
      ) : (
        <span className="text-sm text-foreground">{ingredient.name}</span>
      )}
      <DietaryBadges
        ingredient={ingredient}
        glutenFreeConfirmed={glutenFreeConfirmed}
        lactoseFreeConfirmed={lactoseFreeConfirmed}
      />
      {canEdit && (
        <Button variant="ghost"
          type="button"
          disabled={deleteIngredient.isPending}
          onClick={() =>
            deleteIngredient.mutate(ingredient.id, {
              onSuccess: onChanged,
              onError: (err) => handleMutationError(err, 'Failed to remove ingredient'),
            })
          }
          className="ml-auto flex min-h-[44px] min-w-[44px] shrink-0 items-center justify-center rounded text-muted-foreground hover:text-foreground transition-colors"
          aria-label={`Remove ingredient ${ingredient.name}`}
        >
          <X className="size-4" />
        </Button>
      )}
    </div>
  )
}
