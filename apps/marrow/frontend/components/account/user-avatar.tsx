'use client'

import { useState } from 'react'
import Image from 'next/image'
import { useAccount, useAvatarCacheBust } from '@/lib/api/hooks'
import { cn } from '@f0rge/ui'

interface UserAvatarProps {
  size?: 'xs' | 'sm' | 'md' | 'lg'
  className?: string
}

const sizes = {
  xs: [24, 'size-6 text-xs'],
  sm: [36, 'size-9 text-[13px]'],
  md: [64, 'size-16 text-2xl'],
  lg: [72, 'size-[72px] text-2xl'],
} as const

export function UserAvatar({ size = 'sm', className }: UserAvatarProps) {
  const { data } = useAccount()
  const { data: version } = useAvatarCacheBust()
  const [failedVersion, setFailedVersion] = useState<number | null>(null)
  const [px, classes] = sizes[size]

  if (data?.has_custom_avatar && failedVersion !== version) {
    return (
      <Image
        src={`/api/v1/account/avatar?v=${version}`}
        alt=""
        width={px}
        height={px}
        unoptimized
        onError={() => setFailedVersion(version)}
        className={cn('rounded-full object-cover', classes, className)}
      />
    )
  }

  const name = data?.display_name || data?.handle || data?.email.split('@')[0] || ''
  const initials = name.trim().split(/\s+/).slice(0, 2).map((part) => Array.from(part)[0]).join('')
  return (
    <span
      className={cn('inline-flex items-center justify-center rounded-full bg-muted font-medium', classes, className)}
      aria-hidden
    >
      {initials.toUpperCase()}
    </span>
  )
}
