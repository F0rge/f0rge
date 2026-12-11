"use client";

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";

import { getMe, logout as apiLogout, portalLogout, type AuthUser } from "@/lib/api";

type AuthContextValue = {
  user: AuthUser | null;
  loading: boolean;
  refreshUser: () => Promise<void>;
  logout: (redirectUrl?: string) => Promise<void>;
};

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children, onSignOut, loadIdentity = true }: { children: React.ReactNode; onSignOut: (redirectUrl?: string) => Promise<unknown>; loadIdentity?: boolean }) {
  const [user, setUser] = useState<AuthUser | null>(null);
  const [loading, setLoading] = useState(loadIdentity);

  const pendingIdentity = useRef<Promise<void> | null>(null);
  const refreshUser = useCallback((): Promise<void> => {
    if (!loadIdentity) return Promise.resolve();
    if (pendingIdentity.current) return pendingIdentity.current;
    const pending = getMe().then(
      (me) => { if (pendingIdentity.current === pending) setUser(me); },
      () => { if (pendingIdentity.current === pending) setUser(null); },
    ).finally(() => {
      if (pendingIdentity.current === pending) {
        pendingIdentity.current = null;
        setLoading(false);
      }
    });
    pendingIdentity.current = pending;
    return pending;
  }, [loadIdentity]);

  useEffect(() => {
    void refreshUser();
    return () => { pendingIdentity.current = null; };
  }, [refreshUser]);

  const logout = useCallback(async (redirectUrl?: string) => {
    pendingIdentity.current = null;
    // Cookie cleanup cannot delay or prevent the actual Clerk session sign-out.
    void Promise.allSettled([apiLogout(), portalLogout()]);
    await onSignOut(redirectUrl);
    setUser(null);
  }, [onSignOut]);

  const value = useMemo(
    () => ({ user, loading, refreshUser, logout }),
    [user, loading, refreshUser, logout],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const context = useContext(AuthContext);
  if (!context) {
    throw new Error("useAuth must be used within AuthProvider");
  }
  return context;
}
