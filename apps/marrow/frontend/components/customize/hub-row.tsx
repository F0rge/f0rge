import Link from 'next/link'
import { ChevronRight } from 'lucide-react'

interface HubRowProps {
  href: string
  title: string
  description: string
}

export function HubRow({ href, title, description }: HubRowProps) {
  return (
    <Link
      href={href}
      className="flex min-h-20 items-center justify-between gap-4 border-b border-border py-3.5 text-lg font-semibold hover:text-primary"
    >
      <span>
        {title}
        <small className="mt-1 block text-sm font-normal text-muted-foreground">{description}</small>
      </span>
      <ChevronRight className="size-[18px] shrink-0 text-muted-foreground" aria-hidden />
    </Link>
  )
}
