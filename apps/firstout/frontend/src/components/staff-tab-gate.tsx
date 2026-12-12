"use client";

import { useEffect, useRef, useState, type ReactNode } from "react";
import { useRouter } from "next/navigation";

import { PageLoading } from "@/components/page-loading";
import { StaffTabNotice } from "@/components/staff-tab-notice";
import { bindStaffTab } from "@/lib/staff-fetch";
import { staffTabId, staffTabRequest, type TabResult } from "@/lib/staff-tab";
import styles from "./staff-tab-gate.module.css";

const CHECK_INTERVAL_MS = 5_000;

type GateStatus = TabResult | "checking" | "error" | "reconnecting";
type GateAction = "claim" | "takeover" | "check";

export function StaffTabGate({ children }: { children: ReactNode }) {
  const router = useRouter();
  const [status, setStatus] = useState<GateStatus>("checking");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const retry = useRef<((action: GateAction) => void) | null>(null);
  const workspace = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let current: GateStatus = "checking";
    let lastAdmitted: "active" | "legacy" | null = null;
    let operation: AbortController | null = null;
    let unbind: (() => void) | undefined;
    let channel: BroadcastChannel | undefined;
    try {
      if (typeof BroadcastChannel !== "undefined") channel = new BroadcastChannel("firstout.staff-tabs");
    } catch {
      // The server check still catches a handoff when broadcast is unavailable.
    }

    function change(next: GateStatus) {
      current = next;
      setStatus(next);
    }

    function block() {
      operation?.abort();
      operation = null;
      unbind?.();
      unbind = undefined;
      if (workspace.current) workspace.current.hidden = true;
      lastAdmitted = null;
      change("blocked");
      setWorking(false);
    }

    async function run(action: GateAction) {
      if (operation) return;
      const request = new AbortController();
      operation = request;
      setError(null);
      setWorking(true);
      try {
        const tab = await staffTabId();
        if (request.signal.aborted) return;
        const result = await staffTabRequest(tab, action, request.signal);
        if (request.signal.aborted) return;
        if (result === "blocked") {
          block();
        } else if (result === "signed-out") {
          unbind?.();
          unbind = undefined;
          lastAdmitted = null;
          change(result);
          router.replace("/onboarding");
        } else {
          unbind ??= bindStaffTab(tab, block);
          if (workspace.current) workspace.current.hidden = false;
          lastAdmitted = result;
          change(result);
          if (result === "active" && action !== "check") channel?.postMessage("claimed");
        }
      } catch {
        if (request.signal.aborted) return;
        setError("Firstout could not verify your tab. Try again.");
        if (lastAdmitted) change("reconnecting");
        else if (current !== "blocked") change("error");
      } finally {
        if (operation === request) {
          operation = null;
          setWorking(false);
        }
      }
    }

    const recheck = () => {
      if (lastAdmitted) void run(lastAdmitted === "active" ? "check" : "claim");
    };
    const handleVisibility = () => {
      if (document.visibilityState === "visible") recheck();
    };
    const handlePageHide = (event: PageTransitionEvent) => {
      // A history snapshot must wait for the account check before revealing data.
      if (event.persisted && workspace.current) workspace.current.hidden = true;
    };
    retry.current = (action) => void run(action);
    if (channel) channel.onmessage = recheck;
    window.addEventListener("online", recheck);
    window.addEventListener("focus", recheck);
    window.addEventListener("pagehide", handlePageHide);
    window.addEventListener("pageshow", recheck);
    document.addEventListener("visibilitychange", handleVisibility);
    const interval = window.setInterval(recheck, CHECK_INTERVAL_MS);
    void run("claim");

    return () => {
      operation?.abort();
      unbind?.();
      channel?.close();
      retry.current = null;
      window.clearInterval(interval);
      window.removeEventListener("online", recheck);
      window.removeEventListener("focus", recheck);
      window.removeEventListener("pagehide", handlePageHide);
      window.removeEventListener("pageshow", recheck);
      document.removeEventListener("visibilitychange", handleVisibility);
    };
  }, [router]);

  if (status === "checking" || status === "signed-out") {
    return <main className={styles.content}><PageLoading kind="status" label="Checking your Firstout tab…" /></main>;
  }
  const keepWorkspace = status === "active" || status === "legacy" || status === "reconnecting";
  return (
    <>
      {keepWorkspace && (
        <div ref={workspace} className={styles.workspace} hidden={status === "reconnecting"}>{children}</div>
      )}
      {(status === "blocked" || status === "error" || status === "reconnecting") && (
        <StaffTabNotice
          blocked={status === "blocked"}
          working={working}
          error={error}
          onContinue={() => retry.current?.(status === "blocked" ? "takeover" : "claim")}
        />
      )}
    </>
  );
}
