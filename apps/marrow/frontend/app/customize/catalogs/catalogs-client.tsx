'use client'

import Link from 'next/link'
import { useSearchParams } from 'next/navigation'
import { toast } from 'sonner'
import { TierBanner } from '@/components/customize/tier-banner'
import { CatalogSection } from '@/components/customize/catalog-section'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import { FetchError } from '@f0rge/ui'
import {
  useSupplementCatalog,
  useUpdateSupplementCatalogItem,
  useAddSupplementCatalogItem,
  useMedicationCatalog,
  useUpdateMedicationCatalogItem,
  useAddMedicationCatalogItem,
  useDietTagCatalog,
  useUpdateDietTagCatalogItem,
  useCatalogSuggestions,
} from '@/lib/api/hooks'

export default function CatalogsClient() {
  const param = useSearchParams().get('catalog')
  const catalog = param === 'medications' || param === 'dietTags' ? param : 'supplements'
  const supplementsQuery = useSupplementCatalog(true)
  const medicationsQuery = useMedicationCatalog(true)
  const dietTagsQuery = useDietTagCatalog(true)
  const supplements = supplementsQuery.data ?? []
  const medications = medicationsQuery.data ?? []
  const dietTags = dietTagsQuery.data ?? []
  const selected = { supplements: supplementsQuery, medications: medicationsQuery, dietTags: dietTagsQuery }[catalog]
  const { data: suggestions } = useCatalogSuggestions()

  const updateSupplement = useUpdateSupplementCatalogItem()
  const addSupplement = useAddSupplementCatalogItem()
  const updateMedication = useUpdateMedicationCatalogItem()
  const addMedication = useAddMedicationCatalogItem()
  const updateDietTag = useUpdateDietTagCatalogItem()


  function handleToggleSupplement(key: string, currentArchived: boolean) {
    updateSupplement.mutate(
      { key, data: { archived: !currentArchived } },
      { onError: () => toast.error('Failed to update supplement') },
    )
  }

  function handleToggleMedication(key: string, currentArchived: boolean) {
    updateMedication.mutate(
      { key, data: { archived: !currentArchived } },
      { onError: () => toast.error('Failed to update medication') },
    )
  }

  function handleToggleDietTag(key: string, currentArchived: boolean) {
    updateDietTag.mutate(
      { key, data: { archived: !currentArchived } },
      { onError: () => toast.error('Failed to update diet tag') },
    )
  }

  function handleAddSupplement(key: string, label: string) {
    addSupplement.mutate(
      { key, label },
      {
        onSuccess: () => toast.success(`Added ${label}`),
        onError: () => toast.error('Failed to add supplement'),
      },
    )
  }

  function handleAddMedication(key: string, label: string) {
    addMedication.mutate(
      { key, label },
      {
        onSuccess: () => toast.success(`Added ${label}`),
        onError: () => toast.error('Failed to add medication'),
      },
    )
  }

  const supplementSuggestions = [
    ...(suggestions?.supplements ?? []),
    ...(suggestions?.bulk_supplements ?? []),
  ]
  const medicationSuggestions = [
    ...(suggestions?.medications ?? []),
    ...(suggestions?.bulk_medications ?? []),
  ]

  const activeSupplements = supplements.filter((s) => !s.archived).length
  const activeMedications = medications.filter((m) => !m.archived).length
  const activeDietTags = dietTags.filter((d) => !d.archived).length

  return (
    <CustomizeDetail page="catalogs" section={catalog === 'dietTags' ? 'food' : catalog}>

      <TierBanner tier="catalog">
        Check an item to include it in your daily check-in. Unchecking it keeps past entries intact.
      </TierBanner>

      <nav className="customize-tabs" aria-label="Catalog">
        {Object.entries({ supplements: 'Supplements', medications: 'Medications', dietTags: 'Diet tags' }).map(([id, label]) => (
          <Link
            key={id}
            href={`/customize/catalogs?catalog=${id}`}
            aria-current={catalog === id ? 'page' : undefined}
          >
            {label}
          </Link>
        ))}
      </nav>

      {selected.isError ? (
        <FetchError message="Could not load this catalog." onRetry={() => selected.refetch()} />
      ) : selected.isLoading ? (
        <div className="mt-4 space-y-3">
          <div className="h-5 w-28 animate-pulse rounded bg-muted" />
          <div className="h-10 w-full animate-pulse rounded bg-muted" />
          <div className="h-5 w-28 animate-pulse rounded bg-muted" />
          <div className="h-10 w-full animate-pulse rounded bg-muted" />
        </div>
      ) : catalog === 'supplements' ? (
        <CatalogSection
          key={catalog}
          title="Supplements"
          items={supplements}
          suggestions={supplementSuggestions}
          onToggleArchive={handleToggleSupplement}
          onAddSuggestion={handleAddSupplement}
          selectedCount={activeSupplements}
          totalCount={supplements.length}
        />
      ) : catalog === 'medications' ? (
        <CatalogSection
          key={catalog}
          title="Medications"
          items={medications}
          suggestions={medicationSuggestions}
          onToggleArchive={handleToggleMedication}
          onAddSuggestion={handleAddMedication}
          selectedCount={activeMedications}
          totalCount={medications.length}
        />
      ) : (
        <CatalogSection
          key={catalog}
          title="Diet tags"
          items={dietTags}
          onToggleArchive={handleToggleDietTag}
          selectedCount={activeDietTags}
          totalCount={dietTags.length}
        />
      )}
    </CustomizeDetail>
  )
}
