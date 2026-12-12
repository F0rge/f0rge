"use client";

import { formatDateTime } from "@/lib/dates";
import { Stack, Tag } from "@carbon/react";
import Link from "next/link";
import { useState } from "react";
import { createWorkspaceTable, type WorkspaceField } from "@/components/record-workspace";
import { canViewCostAudit, type AuditEvent } from "@/lib/api";
import { useAuth } from "@/lib/auth";

import { AdminPageHeader } from "@/components/administration";
import styles from "./audit.module.css";

interface AuditContext {
  canViewCost: boolean;
  selectedId: string | null;
  toggle: (event: AuditEvent) => void;
}

/** The Source column: MCP events carry their origin (Firstout's own agent or an MCP token). */
function auditSourceLabel(event: Pick<AuditEvent, "source" | "origin">): string {
  if (event.source === "mcp") return event.origin === "firstout" ? "Firstout" : "MCP";
  return event.source === "cost" ? "Cost" : "Books";
}

const AuditTable = createWorkspaceTable<AuditEvent, AuditContext>({
  id: "audit",
  title: "Activity register",
  plural: "events",
  singular: "event",
  source: { kind: "server", resource: "audit-events" },
  defaultSort: "-at",
  getRowId: (event) => event.id,
  getRowLabel: (event) => event.summary,
  searchPlaceholder: "Search by event, person or record ID",
  empty: { title: "No activity yet", description: "Activity will appear here when records change." },
  fields: ({ canViewCost }): WorkspaceField[] => [
    { key: "at", label: "When", type: "date" },
    { key: "summary", label: "Event", type: "text" },
    {
      key: "source", label: "Source", type: "enum", quick: true, allLabel: "All sources",
      // Cost events are only listed for viewers with stock.cost.view.
      options: [
        { value: "mcp", label: "MCP tokens" },
        { value: "books", label: "Books" },
        ...(canViewCost ? [{ value: "cost", label: "Cost" }] : []),
      ],
    },
    {
      key: "origin", label: "Origin", type: "enum", nullable: true,
      options: [{ value: "firstout", label: "Firstout" }, { value: "mcp", label: "MCP" }],
    },
    { key: "actor", label: "Changed by", type: "text" },
    { key: "record_id", label: "Record ID", type: "text", nullable: true },
    { key: "operation_id", label: "Operation ID", type: "text", nullable: true },
  ],
  columns: [
    { key: "at", label: "When (SAST)", sortable: true, render: (event) => formatDateTime(event.at) },
    {
      key: "summary", label: "Event", sortable: true,
      render: (event, { selectedId, toggle }) => (
        <button className={styles.link} aria-expanded={selectedId === event.id} onClick={() => toggle(event)}>
          {event.summary}
        </button>
      ),
    },
    {
      key: "source", label: "Source", sortable: true,
      render: (event) => <Tag type={event.source === "cost" ? "purple" : "gray"}>{auditSourceLabel(event)}</Tag>,
    },
    { key: "actor", label: "Changed by", sortable: true, render: (event) => event.actor },
  ],
});

export default function AuditPage() {
  const { user } = useAuth();
  const [selected, setSelected] = useState<AuditEvent | null>(null);

  return (
    <Stack gap={5}>
      <AdminPageHeader
        title="Audit log"
        description="Look up who changed a record or used an MCP token."
      />
      <AuditTable
        context={{
          canViewCost: canViewCostAudit(user),
          selectedId: selected?.id ?? null,
          toggle: (event) => setSelected(selected?.id === event.id ? null : event),
        }}
      />
      {selected && (
        <section className={styles.panel}>
          <Stack gap={3}>
            <h2 className="cds--type-heading-03">{selected.summary}</h2>
            <p>
              {selected.actor} · {formatDateTime(selected.at)} SAST
            </p>
            {selected.record_id && <p>Record ID · {selected.record_id}</p>}
            {selected.operation_id && <p>Operation ID · {selected.operation_id}</p>}
            {selected.href && <Link className="cds--link" href={selected.href}>
              Open related record
            </Link>}
          </Stack>
        </section>
      )}
    </Stack>
  );
}
