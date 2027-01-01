'use client'

import type { ReactNode } from 'react'
import type { Entry } from '@/lib/api/types'
import type { CardId } from '@/lib/checkin/card-order'
import type { CheckinBoardState } from './use-checkin-board-state'
import {
  FoodCard,
  WellbeingCard,
  GutCard,
  SupplementsCard,
  MedicationsCard,
  SymptomsCard,
  TrackersCard,
  NotesCard,
} from './cards'

interface BuildCheckinCardRenderersOptions {
  date: string
  existingEntry?: Entry | null
  state: CheckinBoardState
  onOpenPhotoFocus: (photoId: number) => void
}

export function buildCheckinCardRenderers({
  date,
  existingEntry,
  state,
  onOpenPhotoFocus,
}: BuildCheckinCardRenderersOptions): Record<CardId, () => ReactNode> {
  const { current, update } = state
  const collapseProps = (id: CardId) => ({
    collapsed: state.isCardCollapsed(id),
    onToggleCollapsed: () => state.toggleCardCollapsed(id),
  })

  return {
    food: () => (
      <FoodCard
        date={date}
        existingEntry={existingEntry}
        existingPhotos={state.photos}
        mealsComplete={current.meals_complete}
        onMealAdded={state.mealAdded}
        onMealsCompleteChange={(value) => update({ meals_complete: value })}
        dietRisk={current.diet_risk}
        onDietToggle={state.toggleDiet}
        ensureEntryExists={state.ensureEntryExists}
        onOpenPhotoFocus={onOpenPhotoFocus}
        {...collapseProps('food')}
      />
    ),
    wellbeing: () => (
      <WellbeingCard
        date={date}
        flare={current.flare}
        onFlareChange={(value) => update({ flare: value })}
        overall={current.overall}
        onOverallChange={(value) => update({ overall: value })}
        sleepQuality={current.sleep_quality}
        onSleepQualityChange={(value) => update({ sleep_quality: value })}
        stress={current.stress}
        onStressChange={(value) => update({ stress: value })}
        fivePoint={state.fivePoint}
        {...collapseProps('wellbeing')}
      />
    ),
    gut: () => (
      <GutCard
        bloating={current.bloating}
        onBloatingChange={(value) => update({ bloating: value })}
        stoolStatus={current.stool_status}
        onStoolStatusChange={(value) => update({ stool_status: value })}
        bristolType={current.bristol_type}
        onBristolTypeChange={(value) => update({ bristol_type: value })}
        stoolCompleteness={current.stool_completeness}
        onStoolCompletenessChange={(value) => update({ stool_completeness: value })}
        {...collapseProps('gut')}
      />
    ),
    supplements: () => (
      <SupplementsCard
        value={current.supplements}
        onChange={(supplements) => update({ supplements })}
        {...collapseProps('supplements')}
      />
    ),
    medications: () => (
      <MedicationsCard
        value={current.medications}
        onChange={(value) => update({ medications: value })}
        {...collapseProps('medications')}
      />
    ),
    symptoms: () => (
      <SymptomsCard
        date={date}
        value={current.symptoms_json}
        onChange={(value, events) =>
          update({ symptoms_json: value, symptom_events: events ?? current.symptom_events })
        }
        events={current.symptom_events}
        onEventsChange={(value) => update({ symptom_events: value })}
        {...collapseProps('symptoms')}
      />
    ),
    trackers: () => (
      <TrackersCard
        alcoholUnits={current.alcohol_units}
        onAlcoholUnitsChange={(value) => update({ alcohol_units: value })}
        caffeineServings={current.caffeine_servings}
        onCaffeineServingsChange={(value) => update({ caffeine_servings: value })}
        sick={current.sick}
        onSickChange={(value) => update({ sick: value })}
        hotShower={current.hot_shower}
        onHotShowerChange={(value) => update({ hot_shower: value })}
        date={date}
        {...collapseProps('trackers')}
      />
    ),
    notes: () => (
      <NotesCard
        entryKey={date}
        value={current.notes}
        onChange={(notes) => update({ notes })}
        onBlur={(notes) => state.autosave.flush({ notes })}
        {...collapseProps('notes')}
      />
    ),
  }
}
