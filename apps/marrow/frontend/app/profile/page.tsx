import { Suspense } from 'react'
import Link from 'next/link'
import { ArrowLeft, ChevronRight } from 'lucide-react'
import { PageShell } from '@/components/layout/page-shell'
import { ProfileHeader } from '@/components/profile/profile-header'
import { ProfileOverview } from '@/components/profile/profile-overview'
import { MealGrids } from '@/components/profile/meal-grids'
import './profile.css'

const links = [
  ['Edit account', '/account'],
  ['Customize check-in', '/customize'],
  ['Appearance', '/settings?panel=appearance'],
  ['Hidden meals', '/settings?panel=hidden'],
  ['All settings', '/settings'],
] as const

export default function ProfilePage() {
  return (
    <PageShell className="personal-page">
      <Link href="/checkin" className="personal-back"><ArrowLeft size={17} aria-hidden />Back to check-in</Link>
      <ProfileHeader />
      <div className="personal-body">
        <nav aria-label="Profile settings">
          {links.map(([label, href]) => (
            <Link key={href} href={href}>{label}<ChevronRight size={18} aria-hidden /></Link>
          ))}
        </nav>
        <Suspense fallback={<div className="h-52 animate-pulse rounded-xl bg-muted" />}>
          <MealGrids />
        </Suspense>
        <ProfileOverview />
      </div>
    </PageShell>
  )
}
