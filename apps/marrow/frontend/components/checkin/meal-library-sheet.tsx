'use client'

import { useState } from 'react'
import { Button, FetchError, Input } from '@f0rge/ui'
import { ArrowRight, ChevronRight, Search } from 'lucide-react'
import { usePlatformMeals, useRecentMeals } from '@/lib/api/hooks'
import { useFocusScrollIntoView } from '@/hooks/keyboard-viewport'
import type { MealSource } from './meal-draft'
import { MealThumbnail } from './meal-thumbnail'
import { LogAgainRow } from './log-again-sheet'
import styles from './meal-logging.module.css'

export type Shelf = 'library' | 'recent'

interface MealLibraryProps {
  initial: Shelf
  onSelect: (source: MealSource) => void
}

export function MealLibrary({ initial, onSelect }: MealLibraryProps) {
  const [source, setSource] = useState(initial)
  const [filter, setFilter] = useState('')
  const [category, setCategory] = useState('')
  const [limit, setLimit] = useState(7)
  const onFocusScroll = useFocusScrollIntoView()
  const recent = source === 'recent'
  const query = filter.toLowerCase().trim()
  const history = useRecentMeals(100)
  const library = usePlatformMeals({ enabled: !recent })
  const current = recent ? history : library
  const categories = [...new Set(library.data?.map((dish) => dish.cuisine).filter(Boolean))].sort()
  const match = (fields: string[]) => fields.some((name) => name.toLowerCase().includes(query))
  const previous = (history.data ?? []).filter((item) =>
    match([item.dish_name, ...(item.ingredients ?? []), ...item.diet_flags]))
  const dishes = (library.data ?? []).filter((item) =>
    (!category || category === item.cuisine) && match([item.name, item.slug, item.cuisine, ...item.ingredients, ...item.diet_flags]))
  const count = recent ? previous.length : dishes.length

  function browse(next: Shelf) {
    setSource(next)
    setLimit(7)
    setCategory('')
  }

  return (
    <div className={styles.sources}>
      <div className={styles.segment} role="group" aria-label="Meal source">
        <Button type="button" variant="ghost" aria-pressed={recent} onClick={() => browse('recent')}>Recent meals</Button>
        <Button type="button" variant="ghost" aria-pressed={!recent} onClick={() => browse('library')}>Meal library</Button>
      </div>
      <div className={styles.search}>
        <div>
          <Search size={17} aria-hidden />
          <Input type="search" autoComplete="off" aria-label="Find a meal or ingredient"
            placeholder="Search meals or ingredients" value={filter} onFocus={onFocusScroll}
            onChange={(event) => { setFilter(event.currentTarget.value); setLimit(7) }}
            onKeyDown={(event) => {
              if (event.key === 'Escape' && filter) {
                event.preventDefault()
                event.stopPropagation()
                setFilter('')
              }
            }} />
        </div>
        {!recent && categories.length > 1 && (
          <select aria-label="Cuisine" value={category}
            onChange={(event) => { setCategory(event.currentTarget.value); setLimit(7) }}>
            <option value="">All cuisines</option>
            {categories.map((name) => <option key={name}>{name}</option>)}
          </select>
        )}
      </div>
      {current.isError ? <FetchError message="Couldn’t load meals." onRetry={() => void current.refetch()} /> :
        current.isPending ? <p className={styles.loading} role="status">Loading meals…</p> :
          count === 0 ? <div>
            <p role="status">No {recent ? 'recent ' : ''}meals found.</p>
            {recent ? <Button type="button" className={styles.link} variant="ghost" onClick={() => browse('library')}>
              Search the library<ArrowRight />
            </Button> : (filter || category) && (
              <Button type="button" className={styles.link} variant="ghost"
                onClick={() => { setFilter(''); setCategory('') }}>Clear filters</Button>
            )}
          </div> : (
            <div className={styles.list}>
              {recent ? previous.slice(0, limit).map((meal) => (
                <LogAgainRow key={meal.source_photo_id} meal={meal} onSelect={() => onSelect({ kind: 'recent', meal })} />
              )) : dishes.slice(0, limit).map((meal) => (
                <Button type="button" key={meal.id} variant="ghost" className={styles.row}
                  onClick={() => onSelect({ kind: 'library', meal })}>
                  <MealThumbnail iconKey={meal.icon_key} />
                  <span className={styles.title}>
                    <strong>{meal.name}</strong>
                    <small>{meal.ingredients.join(', ')}</small>
                  </span>
                  <ChevronRight className="size-4" aria-hidden />
                </Button>
              ))}
              {count > limit && <Button variant="ghost" type="button" className={styles.link}
                onClick={() => setLimit(limit + 12)}>Show more</Button>}
            </div>
          )}
    </div>
  )
}
