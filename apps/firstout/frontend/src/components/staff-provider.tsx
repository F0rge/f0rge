"use client";

import { PageLoading } from "@/components/page-loading";
import { AuthPageLoading, ClerkSignInLoading, ClerkWidgetLoading } from "@/components/auth-loading";
import loadingStyles from "@/components/auth-loading.module.css";

import {
  ClerkProvider,
  OrganizationSwitcher,
  SignIn,
  SignUp,
  useAuth as useClerkAuth,
  useClerk,
} from "@clerk/nextjs";
import dynamic from "next/dynamic";
import Link from "next/link";
import { isLanding } from "@/components/landing/route";
import { usePathname, useRouter } from "next/navigation";
import { InlineNotification } from "@carbon/react";
import { QueryClientProvider } from "@tanstack/react-query";
import { createContext, useContext, useEffect, useState, useSyncExternalStore, type ReactNode } from "react";
import { workspaceIdentity } from "@/lib/record-workspace";
import { AuthProvider, useAuth } from "@/lib/auth";
import { createQueryClient } from "@/lib/query-client";
import { SettingsDraftsProvider } from "@/components/settings-drafts";
import { StaffTabGate } from "@/components/staff-tab-gate";
import { isPublicAuthPath } from "@/lib/auth-routes";
import { staffTabId, staffTabRequest } from "@/lib/staff-tab";
import { organisationDestination } from "@/lib/organisations";
import {
  setStaffTokenGetter,
  subscribeStaffTransport,
  staffTransportReady,
  staffTransportServerReady,
} from "@/lib/staff-fetch";

const LandingPage = dynamic(() => import("@/components/landing/landing-page"));
const subscribeHostname = () => () => {};

export const clerkEnabled = Boolean(
  process.env.NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY,
);
const StaffSessionContext = createContext({ signedIn: false });
export const useStaffSession = () => useContext(StaffSessionContext);

const appearance = {
  variables: {
    colorPrimary: "#0f62fe",
    borderRadius: "0",
    fontFamily: '"IBM Plex Sans", sans-serif',
  },
};
// Created under the keyed AuthProvider, so a new session or organisation starts with an empty cache.
function QueryProvider({ children }: { children: ReactNode }) {
  const { user, refreshUser } = useAuth();
  return <SessionQueries key={workspaceIdentity(user)} refreshUser={refreshUser}>{children}</SessionQueries>;
}
function SessionQueries({ children, refreshUser }: { children: ReactNode; refreshUser: () => Promise<void> }) {
  const [client] = useState(() => createQueryClient(refreshUser));
  return <QueryClientProvider client={client}>{children}</QueryClientProvider>;
}
function ClerkSession({ children, hostname }: { children: ReactNode; hostname: string }) {
  const pathname = usePathname();
  const trade = pathname.startsWith("/trade");
  // Only active sessions enter the app; personal sessions can choose a workspace.
  const { isLoaded, isSignedIn, getToken, orgId, sessionId } = useClerkAuth();
  const { signOut } = useClerk();
  const ready = useSyncExternalStore(
    subscribeStaffTransport,
    staffTransportReady,
    staffTransportServerReady,
  );
  useEffect(() => {
    if (!isLoaded) return;
    setStaffTokenGetter(getToken);
    return () => setStaffTokenGetter(null);
  }, [isLoaded, getToken]);
  if (!ready || !isLoaded || !hostname)
    return (
      <AuthPageLoading pathname={pathname} fallback={
        <main className={loadingStyles.session}>
          <PageLoading kind="status" label="Checking your session…" />
        </main>
      } />
    );
  if (isLanding(pathname, hostname, Boolean(isSignedIn))) return <LandingPage />;
  const gateTab = Boolean(isSignedIn && sessionId && orgId && !isPublicAuthPath(pathname));
  const workspaceKey = `${sessionId ?? "none"}:${orgId ?? "none"}:${trade ? "trade" : "staff"}`;
  const signOutCurrent = async (redirectUrl?: string) => {
    const destination = redirectUrl ?? (trade ? "/trade/login" : "/clerk-login");
    if (gateTab && sessionId) {
      const result = await staffTabRequest(await staffTabId(), "sign-out");
      // A blocked tab may share Clerk's browser session with the active tab.
      // Only a successful server-side ownership check may revoke it.
      if (result === "blocked") return;
      if (result === "signed-out") {
        window.location.assign(destination);
        return;
      }
      if (result === "active") {
        await signOut({ sessionId, redirectUrl: destination }).catch(() => {
          window.location.assign(destination);
        });
        return;
      }
    }
    await signOut({ redirectUrl: destination });
  };
  // Drop all mounted tenant UI state whenever the signed active organisation changes.
  const workspace = (
    <AuthProvider key={workspaceKey} loadIdentity={!trade} onSignOut={signOutCurrent}>
      <QueryProvider>
        <SettingsDraftsProvider>{children}</SettingsDraftsProvider>
      </QueryProvider>
    </AuthProvider>
  );
  return (
    <StaffSessionContext.Provider value={{ signedIn: Boolean(isSignedIn) }}>
      {gateTab ? <StaffTabGate key={workspaceKey}>{workspace}</StaffTabGate> : workspace}
    </StaffSessionContext.Provider>
  );
}
export function StaffProvider({ children }: { children: ReactNode }) {
  const pathname = usePathname();
  const trade = pathname.startsWith("/trade");
  const hostname = useSyncExternalStore(subscribeHostname, () => window.location.hostname, () => "");
  if (!clerkEnabled && pathname === "/") {
    if (!hostname) return <PageLoading kind="status" label="Loading Firstout…" />;
    if (isLanding(pathname, hostname, false)) return <LandingPage />;
  }
  if (!clerkEnabled) return <main className="firstout-login-page"><InlineNotification kind="error" title="Sign-in unavailable" subtitle="Clerk sign-in has not been configured. Contact the administrator." hideCloseButton /></main>;
  return (
    <ClerkProvider
      appearance={appearance}
      signInUrl={trade ? "/trade/login" : "/clerk-login"}
      signUpUrl={trade ? "/trade/sign-up" : "/sign-up"}
      signInFallbackRedirectUrl={trade ? "/trade/catalogue" : "/onboarding"}
      signUpFallbackRedirectUrl={trade ? "/trade/catalogue" : "/onboarding"}
    >
      <ClerkSession hostname={hostname}>{children}</ClerkSession>
    </ClerkProvider>
  );
}
function SignedInSwitcher() {
  const { isSignedIn } = useClerkAuth();
  if (!isSignedIn) return null;
  return (
      <OrganizationSwitcher
        hidePersonal
        organizationProfileMode="navigation"
        organizationProfileUrl="/organisation"
        createOrganizationMode="navigation"
        createOrganizationUrl="/onboarding"
        afterSelectOrganizationUrl={(organisation) => organisation.slug
          ? organisationDestination(organisation.slug, window.location.host)
          : "/onboarding"}
        appearance={{
          ...appearance,
          elements: {
            rootBox: "firstout-organisation-switcher",
            organizationSwitcherTrigger: "firstout-organisation-switcher-trigger",
            organizationPreviewMainIdentifier: "firstout-organisation-switcher-name",
          },
        }}
      />
  );
}
export function StaffOrganizationSwitcher() {
  return clerkEnabled ? <SignedInSwitcher /> : null;
}
function ClerkSignInOrOrganisation() {
  // Clerk must finish pending MFA/password-reset/organisation tasks before continuing.
  const { isSignedIn } = useClerkAuth();
  const pathname = usePathname();
  return isSignedIn ? <ContinueToOnboarding /> : (
    <SignIn
      routing="path"
      path="/clerk-login"
      appearance={appearance}
      forceRedirectUrl="/onboarding"
      signUpUrl="/sign-up"
      fallback={<ClerkSignInLoading pathname={pathname} />}
    />
  );
}

function ContinueToOnboarding() {
  const router = useRouter();
  useEffect(() => { router.replace("/onboarding"); }, [router]);
  return <Link className="cds--link" href="/onboarding">Continue to your organisations</Link>;
}
export function ClerkStaffSignIn() {
  return clerkEnabled ? (
    <ClerkSignInOrOrganisation />
  ) : (
    <p>
      Sign-in is unavailable. Contact the administrator.
    </p>
  );
}

function ClerkSignUpOrOrganisation() {
  const { isSignedIn } = useClerkAuth();
  return isSignedIn ? <ContinueToOnboarding /> : (
    <SignUp
      routing="path"
      path="/sign-up"
      appearance={appearance}
      forceRedirectUrl="/onboarding"
      signInUrl="/clerk-login"
      fallback={<ClerkWidgetLoading mode="sign-up" />}
    />
  );
}

export function ClerkStaffSignUp() {
  return clerkEnabled ? <ClerkSignUpOrOrganisation /> : <p>Sign-up is unavailable. Contact the administrator.</p>;
}
