'use client'

import { useQueryClient } from '@tanstack/react-query'
import { Button, FetchError } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { Check, RefreshCw } from 'lucide-react'
import { usePhotoAnalysis, useRetryAnalysis, useUpdateDietaryConfirm, useConfirmAnalysis } from '@/lib/api/hooks'
import { IngredientEditor } from './ingredient-editor'
import { IngredientRow } from './meal-ingredient-row'
import styles from '@/components/checkin/meal-logging.module.css'

interface PhotoAnalysisProps {
  photoId: number
  mode?: 'view' | 'edit'
  isSharedMeal?: boolean
  hideTitle?: boolean
}

export function PhotoAnalysis({ photoId, mode = 'edit', isSharedMeal = false, hideTitle = false }: PhotoAnalysisProps) {
  const { data: analysis, isLoading, isError, refetch } = usePhotoAnalysis(photoId, { sharedMeal: isSharedMeal })
  const retry = useRetryAnalysis()
  const dietary = useUpdateDietaryConfirm()
  const confirm = useConfirmAnalysis()
  const client = useQueryClient()
  const canEdit = mode === 'edit'

  if (isLoading) return <p className={styles.loading} role="status">Loading ingredients…</p>
  if (isError) return <FetchError message="Couldn’t load meal analysis." onRetry={() => void refetch()} />
  if (!analysis) {
    return isSharedMeal ? <p className={styles.support} role="status">Waiting for meal analysis…</p> :
      <p className={styles.support}>No analysis available.</p>
  }
  if (analysis.status === 'pending' || analysis.status === 'analyzing') {
    return <p role="status" className={styles.loading}>Analyzing ingredients…</p>
  }
  if (analysis.status === 'failed') {
    return (
      <div className={styles.flex}>
        <p role="alert" className={styles.error}>Couldn’t analyze the photo.</p>
        {canEdit && <Button type="button" className={styles.link} variant="ghost" disabled={retry.isPending}
          onClick={() => retry.mutate(photoId, {
            onError: (reason) => handleMutationError(reason, 'Couldn’t restart analysis.'),
          })}>
          <RefreshCw />Retry
        </Button>}
      </div>
    )
  }
  const confirmed = analysis.status === 'confirmed'
  const visible = analysis.ingredients.filter((item) => item.visible)
  const inferred = analysis.ingredients.filter((item) => !item.visible)
  function refreshMeals() {
    void client.invalidateQueries({ queryKey: ['meals', 'recent'] })
    void client.invalidateQueries({ queryKey: ['photos'] })
  }
  const row = {
    canEdit, onChanged: refreshMeals,
    glutenFreeConfirmed: analysis.gluten_free_confirmed,
    lactoseFreeConfirmed: analysis.lactose_free_confirmed,
  }
  const overrides = [
    { field: 'gluten_free_confirmed', label: 'Gluten-free' },
    { field: 'lactose_free_confirmed', label: 'Lactose-free' },
  ] as const

  return (
    <div className="grid min-w-0 gap-3">
      {!hideTitle && analysis.dish_name && (
        <div className={styles.flex}>
          <strong>{analysis.dish_name}</strong>
          {analysis.dish_confidence != null && <small>{Math.round(analysis.dish_confidence * 100)}% confidence</small>}
          {confirmed && <Check size={16} aria-label="Confirmed" />}
        </div>
      )}
      <strong>Ingredients</strong>
      {!confirmed && <p className={styles.support}>Review the ingredients before confirming this meal.</p>}
      <div>
        {visible.map((item) => <IngredientRow key={item.id} ingredient={item} {...row} />)}
        {inferred.length > 0 && (
          <>
            <p className={styles.support}>Inferred ingredients count toward diet tags.</p>
            {inferred.map((item) => <IngredientRow key={item.id} ingredient={item} {...row} />)}
          </>
        )}
        {!analysis.ingredients.length && <p className={styles.support}>No ingredients recorded.</p>}
      </div>
      {canEdit && (
        <>
          <IngredientEditor photoId={photoId} existingNames={analysis.ingredients.map((item) => item.name)}
            onAdded={refreshMeals} />
          <div className={styles.pills} role="group" aria-label="Dietary confirmations">
            {overrides.map(({ field, label }) => (
              <Button key={field} type="button" variant="ghost" disabled={dietary.isPending}
                aria-pressed={analysis[field]} onClick={() => dietary.mutate({ photoId, [field]: !analysis[field] }, {
                  onSuccess: refreshMeals,
                  onError: (reason) => handleMutationError(reason, 'Couldn’t update dietary confirmation.'),
                })}>
                <Check size={15} aria-hidden />{label}
              </Button>
            ))}
          </div>
          {!confirmed && <Button type="button" className={styles.subtle} disabled={confirm.isPending}
            onClick={() => confirm.mutate(photoId, {
              onSuccess: () => void client.invalidateQueries({ queryKey: ['meals', 'recent'] }),
              onError: (reason) => handleMutationError(reason, 'Couldn’t confirm the ingredients.'),
            })}>
            <Check />Confirm ingredients
          </Button>}
        </>
      )}
    </div>
  )
}
