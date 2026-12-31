'use client'

import { useState } from 'react'
import { Button, Card, CardContent, FetchError } from '@f0rge/ui'
import { PhotoCapture } from '@/components/checkin/photo-capture'
import type { Entry } from '@/lib/api/types'
import { useDietTagCatalog } from '@/lib/api/hooks'
import { CheckinCardHeader } from '@/components/checkin/checkin-card-header'
import type { CheckinCardCollapseProps } from '@/components/checkin/checkin-card-collapse'
import { DietRiskSection } from './food/diet-risk-section'
import { MealCard } from './food/meal-card'
import { mealsInTimeOrder, toggleMealCompletion } from '../meal-draft'
import styles from '../meal-logging.module.css'

interface FoodCardProps extends CheckinCardCollapseProps {
  date: string
  existingEntry?: Entry | null
  existingPhotos: Entry['photos']
  dietRisk: string
  mealsComplete: boolean | null
  onMealsCompleteChange: (value: boolean | null) => void
  onMealAdded: (id: number) => void
  onDietToggle: (id: string) => void
  ensureEntryExists: (requireRow: boolean) => Promise<void>
  onOpenPhotoFocus: (photoId: number) => void
}

export function FoodCard({
  date, existingEntry, existingPhotos, dietRisk, mealsComplete, onMealsCompleteChange, onMealAdded,
  onDietToggle, ensureEntryExists, onOpenPhotoFocus, collapsed, onToggleCollapsed,
}: FoodCardProps) {
  const [all, showAll] = useState(false)
  const catalog = useDietTagCatalog(false)
  const photos = mealsInTimeOrder(existingPhotos)
  const question = 'Have you logged all meals?'

  return (
    <Card className="h-full">
      <CheckinCardHeader title="Food & drinks" tier="core" collapsed={collapsed}
        onToggleCollapsed={onToggleCollapsed} />
      <CardContent className={styles.meals} hidden={collapsed}>
        <PhotoCapture key={date} date={date} ensureEntryExists={ensureEntryExists}
          collapsed={collapsed} onLogged={(id) => {
            showAll(true)
            onMealAdded(id)
          }}>
          {photos.length > 0 && (
            <div className={styles.list}>
              {photos.slice(0, all ? undefined : 3).map((photo) => (
                <MealCard key={photo.id} photo={photo} onOpen={onOpenPhotoFocus}
                  tagLabel={(key) => catalog.data?.find((item) => item.key === key)?.label ?? key} />
              ))}
              {photos.length > 3 && (
                <Button type="button" variant="ghost" aria-expanded={all} className={styles.link}
                  onClick={() => showAll(!all)}>
                  {all ? 'Show less' : `Show all ${photos.length} meals`}
                </Button>
              )}
            </div>
          )}
        </PhotoCapture>
        {catalog.isError ? <FetchError message="Couldn’t load diet tags." onRetry={() => void catalog.refetch()} /> :
          <DietRiskSection existingEntry={existingEntry} existingPhotos={existingPhotos} dietRisk={dietRisk}
            onToggle={onDietToggle} catalog={catalog.data ?? []} catalogLoading={catalog.isLoading} />}
        <div role="group" aria-label={question} className={styles.complete}>
          <span>{question}</span>
          <div className={styles.segment}>
            {[false, true].map((value) => (
              <Button key={String(value)} type="button" variant="ghost" aria-pressed={mealsComplete === value}
                onClick={() => onMealsCompleteChange(toggleMealCompletion(mealsComplete, value))}>
                {value ? 'Yes' : 'No'}
              </Button>
            ))}
          </div>
        </div>
      </CardContent>
    </Card>
  )
}
