"use client";

import { Button, InlineNotification, Theme, Tile } from "@carbon/react";
import { Application, ArrowRight } from "@carbon/icons-react";
import Image from "next/image";
import { useEffect, useId, useRef } from "react";
import styles from "./staff-tab-gate.module.css";

interface StaffTabNoticeProps {
  blocked: boolean;
  working: boolean;
  error: string | null;
  onContinue: () => void;
}

export function StaffTabNotice({ blocked, working, error, onContinue }: StaffTabNoticeProps) {
  const heading = useId();
  const headingRef = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (blocked) headingRef.current?.focus();
  }, [blocked]);
  return (
    <Theme theme="g10" className={styles.gate}>
      <header className={styles.brand}>
        <Image src="/brand/mark-on-dark.png" alt="" width={28} height={28} unoptimized />
        <span className="cds--type-heading-compact-01">Firstout</span>
      </header>
      <main className={styles.content} aria-labelledby={heading}>
        <Tile className={styles.panel}>
          <div className={styles.icon}><Application size={20} aria-hidden="true" /></div>
          <h1 className="cds--type-heading-04" id={heading} ref={headingRef} tabIndex={-1}>
            {blocked ? "Firstout is open in another tab" : "Checking your Firstout tab"}
          </h1>
          {blocked && (
            <>
              <p className={styles.message}>
                Return to the original tab to keep working there. You can also move your session to this tab.
              </p>
              <InlineNotification
                kind="info"
                title="Switching ends access in the original tab."
                subtitle="Unsaved changes there may be lost."
                hideCloseButton
                lowContrast
              />
            </>
          )}
          {error && <InlineNotification kind="error" title={error} hideCloseButton lowContrast />}
          <Button onClick={onContinue} disabled={working} renderIcon={ArrowRight}>
            {working ? "Checking…" : blocked ? "Use this tab" : "Try again"}
          </Button>
        </Tile>
      </main>
    </Theme>
  );
}
