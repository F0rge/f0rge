'use client'
import Link from 'next/link'
import { ArrowUpRight, ChevronRight } from 'lucide-react'
import { Button } from '@f0rge/ui'
import type { Hypothesis } from '@/lib/api/types'
import { comparisonLink } from '@/lib/signals/questions'

export function HypothesisCard({ hypothesis: row, open }: { hypothesis: Hypothesis; open: () => void }) {
  const comparison = comparisonLink(row.cite)
  return (
    <article id={'question-' + row.id} tabIndex={-1}>
      <h3>
        <Button className="question-open" variant="ghost" onClick={open} aria-label={'Edit ' + row.title}>
          <strong>{row.title}</strong>
          <ChevronRight size={17} />
        </Button>
      </h3>
      {row.kill_test && <p>{row.kill_test}</p>}
      {row.last_evidence && <p>{row.last_evidence}</p>}
      {row.next_move && <p>{row.next_move}</p>}
      {row.layer && <p className="question-caption">Layer {row.layer}</p>}
      {comparison ? (
        <Link className="question-link" href={comparison}>
          Open comparison
          <ArrowUpRight size={16} />
        </Link>
      ) : (
        row.cite && <p className="question-caption">{row.cite}</p>
      )}
    </article>
  )
}
