import type { Metadata } from "next";
import Script from "next/script";
import "@carbon/styles/css/styles.css";
import "./globals.css";
import "./workspace.scss";

import { AppShell } from "@/components/app-shell";
import { StaffProvider } from "@/components/staff-provider";
import { draftHistoryBootstrap } from "@/lib/draft-navigation";

export const metadata: Metadata = {
  title: "Firstout",
  description: "Firstout back office — stock, books, and till",
};

export const viewport = {
  width: "device-width",
  initialScale: 1,
};

export default function RootLayout({ children }: { children: React.ReactNode }) {
  return (
    <html lang="en">
      <body>
        <Script id="firstout-draft-history" strategy="beforeInteractive">
          {draftHistoryBootstrap}
        </Script>
        <StaffProvider>
          <AppShell>{children}</AppShell>
        </StaffProvider>
      </body>
    </html>
  );
}
