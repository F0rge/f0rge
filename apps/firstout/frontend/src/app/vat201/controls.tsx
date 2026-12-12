import { useState } from "react";
import { Button, Modal, TextArea, InlineNotification, TextInput } from "@carbon/react";
import { getCurrentQueryData } from "@/lib/query-client";
import { useQueryClient } from "@tanstack/react-query";
import {
  apiFetch,
  createBooksPeriod,
  createVat201Period,
  reopenBooksPeriod,
  reopenVat201Period,
  type BooksPeriod,
  type Vat201Period,
} from "@/lib/api";
import { rangeLabel, type Range } from "@/lib/books-period";
import type { Period } from "../books/period-bar";

export function usePeriodChange() {
  const client = useQueryClient();
  return async () =>
    Promise.all(
      ["books-periods", "vat201-periods", "vat201-detail", "vat-sources", "books-pre-lock"].map((k) =>
        client.invalidateQueries({ queryKey: [k] }),
      ),
    );
}
export function lockThrough(range: Range) {
  return apiFetch<BooksPeriod[]>("/books-periods/lock-through", {
    method: "POST",
    body: JSON.stringify({ period_from: range.from, period_to: range.to }),
  });
}
export function Reopen({
  period,
  range,
  current,
  vat = false,
}: {
  period: BooksPeriod | Vat201Period;
  range: Range;
  current: boolean;
  vat?: boolean;
}) {
  const { id } = period;
  const client = useQueryClient();
  const [open, setOpen] = useState(false),
    [reason, setReason] = useState(""),
    [error, setError] = useState(""),
    [saving, setSaving] = useState(false);
  const changed = usePeriodChange();
  async function submit() {
    if (!reason.trim() || saving) return;
    setSaving(true);
    setError("");
    try {
      const latest = getCurrentQueryData<(BooksPeriod | Vat201Period)[]>(client, [
        vat ? "vat201-periods" : "books-periods",
      ])?.find((b) => b.id === id);
      if (!latest || latest.status !== "locked" || latest.updated_at !== period.updated_at)
        throw new Error("Wait for the period to reload and review it before reopening.");
      await (vat ? reopenVat201Period : reopenBooksPeriod)(id, reason);
      setOpen(false);
      await changed();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not reopen the period.");
    } finally {
      setSaving(false);
    }
  }
  return (
    <>
      <Button
        kind="danger--tertiary"
        disabled={!current}
        size="sm"
        onClick={() => {
          setReason("");
          setError("");
          setOpen(true);
        }}
      >
        Reopen
      </Button>
      <Modal
        open={open}
        modalHeading="Reopen period"
        danger
        primaryButtonText={saving ? "Working…" : "Reopen"}
        secondaryButtonText="Cancel"
        primaryButtonDisabled={!current || !reason.trim() || saving}
        onRequestClose={() => setOpen(false)}
        onRequestSubmit={() => void submit()}
      >
        <p>
          {rangeLabel(range)}.{" "}
          {vat
            ? "The worksheet will use live figures again. Books locks stay in place."
            : "Posting will be allowed again."}
        </p>
        <TextArea
          id={"reason-" + id}
          labelText="Reason"
          required
          maxLength={512}
          value={reason}
          onChange={(e) => setReason(e.target.value)}
        />
        {error && (
          <InlineNotification kind="error" title="Could not reopen period" subtitle={error} hideCloseButton />
        )}
      </Modal>
    </>
  );
}
export function CreatePeriod({ p, range, vat }: { p: Period; range: Range; vat: boolean }) {
  const [from, setFrom] = useState(range.from),
    [to, setTo] = useState(range.to),
    [error, setError] = useState(""),
    [saving, setSaving] = useState(false);
  const changed = usePeriodChange();
  async function create() {
    if (saving || !from || !to || from > to) return;
    setSaving(true);
    setError("");
    try {
      const result = await (vat ? createVat201Period : createBooksPeriod)({
        period_from: from,
        period_to: to,
      });
      await changed();
      p.set({ view: vat ? "vat" : "books", record: result.id, selected: result.period_from });
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not create period.");
    } finally {
      setSaving(false);
    }
  }
  return (
    <div className="book-stack">
      <h3>Create {vat ? "VAT" : "books"} period</h3>
      <TextInput
        id={"from-" + vat}
        labelText="Period from"
        type="date"
        value={from}
        onChange={(e) => setFrom(e.target.value)}
      />
      <TextInput
        id={"to-" + vat}
        labelText="Period to"
        type="date"
        value={to}
        onChange={(e) => setTo(e.target.value)}
        invalid={from > to}
        invalidText="Choose an end date on or after the start."
      />
      {vat && <p>Choose two complete calendar months.</p>}
      <Button kind="tertiary" disabled={saving || !from || !to || from > to} onClick={() => void create()}>
        {saving ? "Creating…" : "Create period"}
      </Button>
      {error && (
        <InlineNotification kind="error" title="Could not create period" subtitle={error} hideCloseButton />
      )}
    </div>
  );
}
