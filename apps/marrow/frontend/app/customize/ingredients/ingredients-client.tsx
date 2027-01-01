'use client'

import { useEffect, useState } from 'react'
import { Search } from 'lucide-react'
import { Badge, Button, FetchError, Input } from '@f0rge/ui'
import { TierBanner } from '@/components/customize/tier-banner'
import { IngredientFormDialog } from '@/components/customize/ingredient-form-dialog'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import { useIngredientCatalog, useArchiveDietaryIngredient } from '@/lib/api/hooks'
import { handleMutationError } from '@f0rge/ui/api'
import type { DietaryIngredient } from '@/lib/api/types'
import { cn } from '@f0rge/ui'
import { categoryLabel, highFodmapAxes } from '@/lib/ingredients'
import { useDebouncedValue } from '@f0rge/ui'

// The catalogue holds a few hundred rows; with no search filter we cap what we
// render so an unfiltered view never paints hundreds of DOM nodes.
const RENDER_CAP = 50

function IngredientRow({
  ing,
  onEdit,
  onToggleArchive,
  archivePending,
}: {
  ing: DietaryIngredient
  onEdit: () => void
  onToggleArchive: () => void
  archivePending: boolean
}) {
  const highFodmap = highFodmapAxes(ing)
  return (
    <article>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span
            className={cn(
              'truncate text-sm font-medium capitalize',
              ing.archived && 'text-muted-foreground line-through',
            )}
          >
            {ing.canonical_name}
          </span>
          {ing.archived && (
            <Badge variant="outline" className="shrink-0">
              Archived
            </Badge>
          )}
        </div>
        <div className="mt-1 flex flex-wrap items-center gap-1">
          <Badge variant="secondary">{categoryLabel(ing.category)}</Badge>
          {ing.histamine_score != null && <Badge variant="outline">H:{ing.histamine_score}</Badge>}
          {ing.contains_gluten && <Badge variant="outline">Gluten</Badge>}
          {ing.contains_dairy && <Badge variant="outline">Dairy</Badge>}
          {highFodmap.length > 0 && (
            <Badge variant="outline">FODMAP↑ {highFodmap.join(', ')}</Badge>
          )}
          {ing.aliases.length > 0 && (
            <Badge variant="ghost">
              {ing.aliases.length} alias{ing.aliases.length > 1 ? 'es' : ''}
            </Badge>
          )}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <Button variant="outline" size="sm" className="min-h-[44px]" aria-label={`Edit ${ing.canonical_name}`} onClick={onEdit}>
          Edit
        </Button>
        <Button
          variant="ghost"
          size="sm"
          className="min-h-[44px]"
          aria-label={`${ing.archived ? 'Restore' : 'Archive'} ${ing.canonical_name}`}
          onClick={onToggleArchive}
          disabled={archivePending}
        >
          {ing.archived ? 'Restore' : 'Archive'}
        </Button>
      </div>
    </article>
  )
}

export default function IngredientsClient() {
  const [limit, setLimit] = useState(RENDER_CAP)
  const [searchInput, setSearchInput] = useState('')
  const search = useDebouncedValue(searchInput, 300)
  const [includeArchived, setIncludeArchived] = useState(false)
  const [addOpen, setAddOpen] = useState(false)
  const [editingId, setEditingId] = useState<number | null>(null)

  const {
    data: ingredients = [],
    isLoading,
    isError,
    refetch,
  } = useIngredientCatalog(search, includeArchived)
  const archive = useArchiveDietaryIngredient()

  const editing = editingId != null ? (ingredients.find((i) => i.id === editingId) ?? null) : null

  useEffect(() => {
    if (editingId != null && !isLoading && !isError && editing == null) {
      const id = setTimeout(() => setEditingId(null), 0)
      return () => clearTimeout(id)
    }
  }, [editingId, editing, isLoading, isError])

  const hasSearch = search.trim().length > 0
  const shown = ingredients.slice(0, limit)
  const hiddenCount = ingredients.length - shown.length

  function handleToggleArchive(ing: DietaryIngredient) {
    archive.mutate(
      { id: ing.id, archived: !ing.archived },
      { onError: (err) => handleMutationError(err, 'Failed to update ingredient') },
    )
  }

  return (
    <CustomizeDetail page="ingredients" section="food" actions={<Button onClick={() => setAddOpen(true)}>Add ingredient</Button>}>

      <TierBanner tier="catalog">
        Edit the tags used to score meals. To change a name, archive the ingredient and add a new one.
        Past scores stay the same.
      </TierBanner>

      {/* Search + show archived */}
      <div className="relative mt-4">
        <Search className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
        <Input
          value={searchInput}
          type="search"
          aria-label="Search ingredients"
          onChange={(e) => {
            setSearchInput(e.target.value)
            setLimit(RENDER_CAP)
          }}
          placeholder="Search ingredients"
          className="min-h-[44px] pl-9"
        />
      </div>
      <label className="mt-2 flex min-h-[44px] items-center gap-2 text-sm text-muted-foreground">
        <input
          type="checkbox"
          checked={includeArchived}
          onChange={(e) => setIncludeArchived(e.target.checked)}
          className="size-4 rounded border-border"
        />
        Show archived
      </label>

      {isError ? (
        <FetchError message="Couldn't load ingredients." onRetry={() => refetch()} />
      ) : isLoading || searchInput !== search ? (
        <div className="mt-4 flex flex-col gap-2">
          {Array.from({ length: 5 }).map((_, i) => (
            <div key={i} className="h-16 w-full animate-pulse rounded-lg bg-muted" />
          ))}
        </div>
      ) : shown.length === 0 ? (
        <p className="mt-6 text-center text-sm text-muted-foreground">
          {hasSearch ? `No ingredients match “${search.trim()}”.` : 'No ingredients yet.'}
        </p>
      ) : (
        <>

          <div className="customize-ingredients">
            {shown.map((ing) => (
              <IngredientRow
                key={ing.id}
                ing={ing}
                onEdit={() => setEditingId(ing.id)}
                onToggleArchive={() => handleToggleArchive(ing)}
                archivePending={archive.isPending}
              />
            ))}
          </div>
          {hiddenCount > 0 && (
            <Button className="mt-4" variant="outline" onClick={() => setLimit(limit + RENDER_CAP)}>
              Show more ({hiddenCount} left)
            </Button>
          )}
        </>
      )}

      {/* Add dialog — key toggles on open so the form resets each time. */}
      <IngredientFormDialog
        key={addOpen ? 'add-open' : 'add-closed'}
        open={addOpen}
        onOpenChange={setAddOpen}
      />

      {/* Edit dialog — mounted only when an ingredient is selected; keyed by id
          so switching rows reseeds the form, but alias add/remove (same id) does not. */}
      {editing && (
        <IngredientFormDialog
          key={editing.id}
          open
          ingredient={editing}
          onOpenChange={(o) => {
            if (!o) setEditingId(null)
          }}
        />
      )}
    </CustomizeDetail>
  )
}
