import { Button, TextInput } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { downloadJournalsCsv, getJournalsReport } from "@/lib/api";
import { JournalsReportTable, journalReportRows } from "../reports/report-tables";
import type { Period } from "../books/period-bar";

export function Journals({ p }: { p: Period }) {
  const applied = p.search.get("source") ?? "";
  const [source, setSource] = useState(applied),
    [error, setError] = useState("");
  const { from, to } = p.range;
  const query = useQuery({
    queryKey: ["reports", "journals", p.identity, p.range, applied],
    queryFn: () => getJournalsReport(from, to, applied),
    enabled: p.ready,
  });
  const rows = useMemo(
    () => query.data && journalReportRows(query.data, p.search.toString()),
    [query.data, p.search],
  );
  return (
    <div className="book-stack">
      <div className="book-row">
        <TextInput
          id="source"
          labelText="Source (optional)"
          placeholder="e.g. manual"
          value={source}
          onChange={(e) => setSource(e.target.value)}
        />
        <Button
          kind="secondary"
          onClick={() => (source === applied ? void query.refetch() : p.set({ source: source || null }))}
        >
          Refresh
        </Button>
        <Button
          kind="tertiary"
          onClick={() => downloadJournalsCsv(from, to, applied).catch((e) => setError(e.message))}
        >
          Download CSV
        </Button>
        {error && <p role="alert">{error}</p>}
      </div>
      <JournalsReportTable
        context={rows}
        rows={rows}
        loading={query.isFetching}
        error={query.error}
        onRetry={() => void query.refetch()}
      />
    </div>
  );
}
