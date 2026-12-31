import type { HTMLAttributes, ReactNode } from 'react'
import { cn } from '@f0rge/ui'

interface PageShellProps extends HTMLAttributes<HTMLDivElement> {
  children: ReactNode
  className?: string
}

/** Shared page container — pages opt into the wider journal grid with daybook-page. */
export function PageShell({ children, className, ...props }: PageShellProps) {
  return (
    <div
      className={cn(
        'page-shell',
        className,
      )}
      {...props}
    >
      {children}
    </div>
  )
}
