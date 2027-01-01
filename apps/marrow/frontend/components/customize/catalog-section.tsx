'use client'

import { useState } from 'react'
import { Search } from 'lucide-react'
import { Button, cn } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { useFocusScrollIntoView } from '@/hooks/keyboard-viewport'

interface CatalogItem {
  key: string
  label: string
  archived: boolean
}

interface SuggestionItem {
  key: string
  label: string
}

interface CatalogSectionProps {
  title: string
  items: CatalogItem[]
  suggestions?: SuggestionItem[]
  onToggleArchive: (key: string, archived: boolean) => void
  onAddSuggestion?: (key: string, label: string) => void
  selectedCount: number
  totalCount: number
}

export function CatalogSection({
  title,
  items,
  suggestions = [],
  onToggleArchive,
  onAddSuggestion,
  selectedCount,
  totalCount,
}: CatalogSectionProps) {
  const [search, setSearch] = useState('')
  const onFocusScroll = useFocusScrollIntoView()
  const existingKeys = new Set(items.map((item) => item.key))
  const availableSuggestions = suggestions.filter((item) => !existingKeys.has(item.key))

  const query = search.trim().toLowerCase()
  const matches = (item: SuggestionItem) =>
    item.label.toLowerCase().includes(query) || item.key.toLowerCase().includes(query)
  const filteredItems = items.filter(matches)
  const filteredSuggestions = availableSuggestions.filter(matches)
  const [visible, setVisible] = useState(8)
  const [suggested, setSuggested] = useState(5)
  const showSuggestions = onAddSuggestion && filteredSuggestions.length > 0

  return (
    <div className="mb-6">
      <div className="mb-2 flex items-center justify-between">
        <h2 className="text-sm font-semibold">{title}</h2>
        <span className="text-xs text-muted-foreground">
          {selectedCount} of {totalCount} active
        </span>
      </div>

      <div className="relative mb-2">
        <TextInput
          type="search"
          value={search}
          onFocus={onFocusScroll}
          aria-label={`Search ${title.toLowerCase()}`}
          onChange={(e) => {
            setSearch(e.currentTarget.value)
            setVisible(8)
            setSuggested(5)
          }}
          placeholder={`Search ${title.toLowerCase()}…`}
          leftSection={<Search className="size-3.5 text-muted-foreground" />}
          classNames={{ input: 'pl-8' }}
        />
      </div>

      <div className="mt-4">
        {filteredItems.length === 0 && !showSuggestions ? (
          <p className="px-3 py-4 text-center text-xs text-muted-foreground">
            {search.trim()
              ? 'No items match your search.'
              : 'No items in this catalog yet.'}
          </p>
        ) : (
          <>
            {filteredItems.slice(0, visible).map((item) => {
              const isActive = !item.archived
              return (
                <label
                  key={item.key}
                  className={cn(
                    'flex min-h-12 cursor-pointer items-center gap-3 border-t px-1 py-2.5',
                    'first:border-t-0 hover:bg-muted/40 transition-colors',
                  )}
                >
                  <input
                    type="checkbox"
                    checked={isActive}
                    onChange={() => onToggleArchive(item.key, item.archived)}
                    className="size-4 shrink-0 accent-primary"
                  />
                  <span
                    className={cn(
                      'text-sm',
                      !isActive && 'text-muted-foreground line-through',
                    )}
                  >
                    {item.label}
                  </span>
                </label>
              )
            })}
            {filteredItems.length > visible && (
              <Button variant="outline" type="button" onClick={() => setVisible(visible + 8)}>
                Show more ({filteredItems.length - visible} left)
              </Button>
            )}
            {showSuggestions && (
              <section className="mt-7">
                <h3 className="mb-2">Suggestions</h3>
                {filteredSuggestions.slice(0, suggested).map((item) => (
                  <div
                    key={item.key}
                    className="flex items-center justify-between gap-3 border-t px-1 py-2"
                  >
                    <span className="text-sm">{item.label}</span>
                    <Button
                      variant="outline"
                      type="button"
                      aria-label={`Add ${item.label}`}
                      onClick={() => onAddSuggestion(item.key, item.label)}
                    >
                      Add
                    </Button>
                  </div>
                ))}
                {filteredSuggestions.length > suggested && (
                  <Button variant="outline" type="button" onClick={() => setSuggested(suggested + 10)}>
                    More suggestions
                  </Button>
                )}
              </section>
            )}
          </>
        )}
      </div>
    </div>
  )
}
