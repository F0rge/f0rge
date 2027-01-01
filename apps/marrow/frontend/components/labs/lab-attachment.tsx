'use client'

import { useState } from 'react'
import { Button, cn } from '@f0rge/ui'
import { Download, FileText } from 'lucide-react'
import type { Lab, SourceKind } from '@/lib/api/types'
import { labAttachmentSrc } from '@/lib/api/hooks/labs'
import { humanSourceFilename } from './lab-attachment-label'

const IMAGE_EXT = /\.(png|jpe?g|webp)$/i
const PDF_EXT = /\.pdf$/i

function isImageAttachment(sourceKind: SourceKind, path: string): boolean {
  return sourceKind === 'image' || IMAGE_EXT.test(path)
}

function isPdfAttachment(sourceKind: SourceKind, path: string): boolean {
  return sourceKind === 'pdf' || PDF_EXT.test(path)
}

function DownloadButton({ labId, className }: { labId: number; className?: string }) {
  return (
    <Button
      variant="outline"
      nativeButton={false}
      className={cn('min-h-11 w-full rounded-full px-5 sm:w-auto', className)}
      render={<a href={labAttachmentSrc(labId, true)} />}
    >
      <Download />
      Download
    </Button>
  )
}

function SourceFilename({ filename }: { filename: string | null }) {
  if (!filename) return null
  return (
    <p className="min-w-0 truncate text-xs text-muted-foreground" title={filename}>
      {filename}
    </p>
  )
}

function LabImageAttachment({ lab }: { lab: Lab }) {
  // imgError resets via remount: LabAttachment keys this component with lab.id.
  const [imgError, setImgError] = useState(false)
  const src = labAttachmentSrc(lab.id)

  return (
    <div className="min-w-0 space-y-2">
      <SourceFilename filename={humanSourceFilename(lab.source_path)} />
      {!imgError ? (
        <a
          href={src}
          target="_blank"
          rel="noopener noreferrer"
          className="block min-w-0 overflow-hidden rounded-xl border border-border bg-muted/30"
          aria-label="View original image"
        >
          {/* A private same-origin scan requires the signed-in session cookie. */}
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img
            key={lab.id}
            src={src}
            alt="Lab scan"
            className="max-h-[min(70dvh,36rem)] w-full cursor-zoom-in object-contain"
            onError={() => setImgError(true)}
          />
        </a>
      ) : (
        <p className="text-sm text-muted-foreground">Image could not be loaded.</p>
      )}
      <DownloadButton labId={lab.id} className="w-full sm:w-auto" />
    </div>
  )
}

function LabPdfAttachment({ lab, preview }: { lab: Lab; preview: boolean }) {
  const inlineSrc = labAttachmentSrc(lab.id)

  return (
    <div className="min-w-0 space-y-2">
      <SourceFilename filename={humanSourceFilename(lab.source_path)} />
      <div className="flex min-w-0 flex-col gap-2 sm:flex-row sm:flex-wrap">
        <Button
          nativeButton={false}
          className="min-h-11 w-full rounded-full px-5 sm:w-auto"
          render={<a href={inlineSrc} target="_blank" rel="noopener noreferrer" />}
        >
          <FileText />
          Open PDF
        </Button>
        <DownloadButton labId={lab.id} className="w-full sm:w-auto" />
      </div>
      {preview ? (
        <div className="min-w-0 overflow-hidden rounded-lg border border-border">
          <iframe
            key={lab.id}
            src={inlineSrc}
            title="Lab PDF preview"
            className="h-64 w-full bg-muted/30"
          />
        </div>
      ) : null}
    </div>
  )
}

function LabFileAttachment({ lab }: { lab: Lab }) {
  return (
    <div className="min-w-0">
      <DownloadButton labId={lab.id} className="w-full sm:w-auto" />
    </div>
  )
}

interface LabAttachmentProps {
  lab: Lab
  className?: string
  /** Only mount the inline preview after the user expands the attachment. */
  pdfPreview?: boolean
}

export function LabAttachment({ lab, className, pdfPreview = false }: LabAttachmentProps) {
  if (!lab.attachment_path) return null

  const { source_kind, attachment_path } = lab

  return (
    <div className={cn('min-w-0', className)}>
      {isImageAttachment(source_kind, attachment_path) ? (
        <LabImageAttachment key={lab.id} lab={lab} />
      ) : isPdfAttachment(source_kind, attachment_path) ? (
        <LabPdfAttachment key={lab.id} lab={lab} preview={pdfPreview} />
      ) : (
        <LabFileAttachment key={lab.id} lab={lab} />
      )}
    </div>
  )
}
