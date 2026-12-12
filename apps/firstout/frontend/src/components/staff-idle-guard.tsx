"use client";

import { ArrowRight, Time } from "@carbon/icons-react";
import { Button, InlineLoading, InlineNotification, Theme, preview__Dialog } from "@carbon/react";
import { useAuth as useClerkAuth } from "@clerk/nextjs";
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from "react";

import { useAuth } from "@/lib/auth";
import {
  formatIdleCountdown,
  observeStaffIdleSession,
  STAFF_IDLE_WARNING_MS,
  type StaffIdleState,
} from "@/lib/staff-idle-session";
import styles from "./staff-idle-guard.module.css";

const { Dialog } = preview__Dialog;

export function StaffIdleGuard({ children }: { children: ReactNode }) {
  const { sessionId } = useClerkAuth();
  return sessionId ? <IdleSession key={sessionId} sessionId={sessionId}>{children}</IdleSession> : children;
}

function IdleSession({ children, sessionId }: { children: ReactNode; sessionId: string }) {
  const { logout } = useAuth();
  const monitor = useRef<ReturnType<typeof observeStaffIdleSession> | null>(null);
  const signingOut = useRef(false);
  const [idle, setIdle] = useState<StaffIdleState | null>(null);
  const [signOutState, setSignOutState] = useState<"signing-out" | "failed" | null>(null);
  const keepWorking = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const descriptionId = useId();

  const signOut = useCallback(async () => {
    if (signingOut.current) return;
    signingOut.current = true;
    setSignOutState("signing-out");
    try {
      await logout();
    } catch {
      signingOut.current = false;
      setSignOutState("failed");
    }
  }, [logout]);

  useEffect(() => {
    const observer = observeStaffIdleSession(sessionId, (state) => {
      setIdle(state);
      if (state.kind === "expired") void signOut();
    });
    monitor.current = observer;
    return () => {
      monitor.current = null;
      observer.dispose();
    };
  }, [sessionId, signOut]);

  useEffect(() => {
    if (idle?.kind === "warning") keepWorking.current?.focus();
  }, [idle?.kind]);

  if (!idle) return null;
  if (signOutState || idle.kind === "expired") {
    return (
      <main className={styles.signOut}>
        {signOutState === "failed" ? (
          <>
            <InlineNotification kind="error" title="Couldn’t sign you out" subtitle="Try again to end your Firstout session." hideCloseButton />
            <Button onClick={() => void signOut()}>Try again</Button>
          </>
        ) : <InlineLoading description="Signing you out…" />}
      </main>
    );
  }

  return (
    <>
      {children}
      <Theme theme="g10">
        <Dialog
          open={idle.kind === "warning"}
          modal
          role="alertdialog"
          className={styles.dialog}
          aria-labelledby={titleId}
          aria-describedby={descriptionId}
          onCancel={(event) => event.preventDefault()}
        >
          <div className={styles.body}>
            <div className={styles.clockIcon}><Time size={20} aria-hidden="true" /></div>
            <h2 className="cds--type-heading-04" id={titleId}>You’ll be signed out soon</h2>
            <p id={descriptionId}>You’ve been inactive in Firstout. Choose <strong>Stay signed in</strong> to keep working.</p>
            {idle.kind === "warning" && (
              <div className={styles.countdown}>
                <div className={styles.countdownLine}>
                  <span>Time until sign-out</span>
                  <span role="timer" aria-label="Time until sign-out" className={styles.time}>
                    {formatIdleCountdown(idle.seconds)}
                  </span>
                </div>
                <progress max={STAFF_IDLE_WARNING_MS / 1000} value={idle.seconds} aria-hidden="true" />
              </div>
            )}
          </div>
          <div className={styles.actions}>
            <Button kind="secondary" onClick={() => void signOut()}>Sign out now</Button>
            <Button ref={keepWorking} renderIcon={ArrowRight} onClick={() => monitor.current?.staySignedIn()}>Stay signed in</Button>
          </div>
        </Dialog>
      </Theme>
    </>
  );
}
