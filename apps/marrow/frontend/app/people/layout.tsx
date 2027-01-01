import type { Metadata } from 'next'
import './people.css'

export const metadata: Metadata = {
  title: 'People',
}

export default function PeopleLayout({ children }: { children: React.ReactNode }) {
  return children
}
