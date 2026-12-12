"use client";

import { Stack, Tag, TextInput, Tile } from "@carbon/react";

import { formatZarAmount, type BankStatementBalance, type BankStatementClosing } from "@/lib/api";
import { formatDate } from "@/lib/dates";

export const EMPTY_CLOSING: BankStatementClosing = {
  closing_balance_zar: null,
  closing_date: null,
};

export function StatementClosingFields({
  id, value, onChange,
}: {
  id: string;
  value: BankStatementClosing;
  onChange: (value: BankStatementClosing) => void;
}) {
  return (
    <Stack gap={4}>
      <TextInput
        id={`${id}-balance`}
        labelText="Closing balance (ZAR)"
        helperText="Optional. Enter the balance shown on the statement."
        inputMode="decimal"
        value={value.closing_balance_zar ?? ""}
        onChange={(event) => onChange({ ...value, closing_balance_zar: event.target.value.trim() || null })}
      />
      <TextInput
        id={`${id}-date`}
        labelText="Closing date"
        type="date"
        value={value.closing_date ?? ""}
        onChange={(event) => onChange({ ...value, closing_date: event.target.value || null })}
      />
    </Stack>
  );
}

export function StatementBalance({
  comparison, error,
}: {
  comparison: BankStatementBalance | null;
  error: string | null;
}) {
  const difference = comparison ? Number(comparison.difference_zar) : null;
  return (
    <Tile>
      <Stack gap={3}>
        <h2 className="cds--type-productive-heading-02">Statement balance</h2>
        {error ? <p role="alert">{error}</p> : comparison ? (
          <>
            <p>Statement balance at {formatDate(comparison.closing_date)}: {formatZarAmount(comparison.closing_balance_zar)}</p>
            <p>Books balance at {formatDate(comparison.closing_date)}: {formatZarAmount(comparison.books_balance_zar)}</p>
            {difference === 0 ? <Tag type="green">Agrees</Tag> : (
              <p>
                The books are {formatZarAmount(comparison.difference_zar.replace(/^-/, ""))}{" "}
                {difference !== null && difference > 0 ? "higher" : "lower"} than the statement.
              </p>
            )}
          </>
        ) : <p>No statement balance entered</p>}
      </Stack>
    </Tile>
  );
}
