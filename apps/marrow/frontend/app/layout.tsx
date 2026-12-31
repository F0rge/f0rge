import type { Metadata, Viewport } from 'next'
import localFont from 'next/font/local'
import { Toaster } from 'sonner'
import { AppShell } from '@/components/layout/app-shell'
import { Providers } from '@/components/providers'
import './globals.css'

const sans = localFont({
  src: './fonts/sans.woff2',
  variable: '--font-sans',
  weight: '400 800',
  display: 'swap',
})
const newsreader = localFont({
  src: './fonts/display.woff2',
  variable: '--font-newsreader',
  weight: '400 600',
  display: 'swap',
})

export const metadata: Metadata = {
  metadataBase: new URL('https://marrow-health.com'),
  title: 'Marrow',
  description: 'Daily symptom check-in and health tracking.',
  appleWebApp: {
    capable: true,
    statusBarStyle: 'default',
    title: 'Marrow',
  },
  openGraph: {
    title: 'Marrow',
    description: 'Daily symptom check-in and health tracking.',
    images: [{ url: '/og-image.png', width: 1200, height: 630, alt: 'Marrow' }],
  },
  twitter: {
    card: 'summary_large_image',
    title: 'Marrow',
    description: 'Daily symptom check-in and health tracking.',
    images: ['/og-image.png'],
  },
}

export const viewport: Viewport = {
  width: 'device-width',
  initialScale: 1,
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: '#FBFAF6' },
    { media: '(prefers-color-scheme: dark)', color: '#171716' },
  ],
}

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <html lang="en" className={`${sans.variable} ${newsreader.variable} h-full antialiased`} suppressHydrationWarning>
      <body className="min-h-full flex flex-col font-sans">
        <Providers>
          <AppShell>{children}</AppShell>
          <Toaster position="top-center" richColors />
        </Providers>
      </body>
    </html>
  )
}
