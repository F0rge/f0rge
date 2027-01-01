export interface EmptyDayDefaultsInput {
  /** Settings and both catalogs have finished loading. */
  defaultsReady: boolean
  /** Active default supplement keys, comma-separated. */
  defaultSupplements: string
  /** Active default symptom severities. */
  defaultSymptoms: Record<string, number>
}

export interface EmptyDayDefaults {
  supplements: string
  symptoms: Record<string, number>
}

/** Seed only days without a saved entry, once both active catalogs are ready. */
export function resolveEmptyDayDefaults(input: EmptyDayDefaultsInput): EmptyDayDefaults {
  if (!input.defaultsReady) {
    return { supplements: '', symptoms: {} }
  }
  return {
    supplements: input.defaultSupplements,
    symptoms: input.defaultSymptoms,
  }
}
