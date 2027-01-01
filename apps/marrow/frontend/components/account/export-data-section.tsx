'use client'

import { Button } from '@f0rge/ui'
import { useState } from 'react'
import { Download } from 'lucide-react'
import { apiGetRaw, handleMutationError } from '@f0rge/ui/api'
import { SettingsSection } from '@/components/settings/settings-section'

export function ExportDataSection() {
  const [exporting, setExporting] = useState(false)

  const handleExportCsv = async () => {
    setExporting(true)
    try {
      const res = await apiGetRaw('/export/feature-matrix.csv')
      const blob = await res.blob()
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      const disposition = res.headers.get('Content-Disposition')
      const match = disposition?.match(/filename="?([^"]+)"?/)
      a.download = match?.[1] ?? 'feature_matrix.csv'
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)
    } catch (err) {
      handleMutationError(err, 'Export failed')
    } finally {
      setExporting(false)
    }
  }

  return (
    <SettingsSection id="account-export" title="Export data">
      <p className="text-sm text-muted-foreground">
        Download your check-ins and health measurements as a CSV file.
      </p>
      <Button
        type="button"
        onClick={handleExportCsv}
        disabled={exporting}
        variant="outline"
      >
        <Download className={`size-4 ${exporting ? 'animate-pulse' : ''}`} />
        {exporting ? 'Exporting…' : 'Download CSV'}
      </Button>
    </SettingsSection>
  )
}
