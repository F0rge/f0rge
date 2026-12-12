"use client";

import { ArrowRight } from "@carbon/icons-react";
import { Button, InlineNotification, Tag } from "@carbon/react";
import { useRef, useState } from "react";
import {
  createWorkspaceTable,
  WorkspaceBulkDialog,
  type WorkspaceOperation,
} from "@/components/record-workspace";
import { type AuthUser, type Location, type Role } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { adminError, isOwnerRole } from "@/lib/staff-administration";
import { type StaffMember, StaffMemberDialog } from "./staff-member-dialog";
import styles from "./users.module.css";

interface MembersContext {
  roles: readonly Role[];
  roleName: (slug: string) => string;
  locationName: (locationId: string | null) => string;
  open: (member: StaffMember, button: HTMLButtonElement) => void;
}
const memberTitle = (member: StaffMember) => member.display_name || member.email;

const MembersTable = createWorkspaceTable<StaffMember, MembersContext>({
  id: "members",
  title: "Team members",
  plural: "members",
  singular: "member",
  source: { kind: "server", resource: "users" },
  lifecycle: { activeLabel: "Active", archivedLabel: "Disabled", allLabel: "All" },
  defaultSort: "display_name",
  getRowId: (member) => member.id,
  getRowLabel: memberTitle,
  searchPlaceholder: "Search by name or email",
  fields: ({ roles }) => [
    { key: "display_name", label: "Display name", type: "text" },
    { key: "email", label: "Email", type: "text" },
    {
      key: "role", label: "Role", type: "enum", quick: true,
      options: roles.map((role) => ({ value: role.slug, label: role.name })),
    },
  ],
  columns: [
    {
      key: "display_name", label: "Team member", sortable: true,
      render: (member, { open }) => (
        <>
          <button type="button" className={styles.memberLink} onClick={(event) => open(member, event.currentTarget)}>
            {memberTitle(member)}
            <ArrowRight size={14} aria-hidden="true" />
          </button>
          <small className={styles.email}>{member.email}</small>
        </>
      ),
    },
    { key: "role", label: "Role", sortable: true, render: (member, { roleName }) => roleName(member.role) },
    {
      key: "default_location_id", label: "Default location",
      render: (member, { locationName }) => locationName(member.default_location_id),
    },
    {
      key: "is_disabled", label: "Status",
      render: (member) => (
        <Tag size="sm" type={member.is_disabled ? "gray" : "green"}>{member.is_disabled ? "Disabled" : "Active"}</Tag>
      ),
    },
  ],
});

export function StaffMembers({
  user, roles, locations, optionsReady, optionsError, retryOptions, onChanged,
}: {
  user: AuthUser;
  roles: Role[];
  locations: Location[];
  optionsReady: boolean;
  optionsError: Error | null;
  retryOptions: () => void;
  onChanged: () => void;
}) {
  const [operation, setOperation] = useState<WorkspaceOperation | null>(null);
  const [member, setMember] = useState<StaffMember | null>(null);
  const [notice, setNotice] = useState("");
  const [refreshKey, setRefreshKey] = useState(0);
  const memberButton = useRef<HTMLButtonElement | null>(null);
  const { refreshUser } = useAuth();
  const roleName = (slug: string) => roles.find((role) => role.slug === slug)?.name ?? slug;
  const locationName = (locationId: string | null) =>
    locationId ? locations.find((location) => location.id === locationId)?.name ?? "Unavailable location" : "No default";
  const actorIsOwner = isOwnerRole(user.role, roles);
  const mayManage = (item: StaffMember) =>
    item.id === user.id || (optionsReady && (actorIsOwner || !isOwnerRole(item.role, roles)));

  function changed(message: string) {
    onChanged();
    setRefreshKey((key) => key + 1);
    setNotice(message);
  }

  return (
    <>
      {notice && <InlineNotification lowContrast kind="success" title={notice} onCloseButtonClick={() => setNotice("")} />}
      {optionsError && (
        <div className={styles.feedback}>
          <InlineNotification lowContrast kind="error" title="Roles or locations unavailable" subtitle={adminError(optionsError, "Could not load directory details.")} hideCloseButton />
          <Button size="sm" kind="tertiary" onClick={retryOptions}>Retry roles and locations</Button>
        </div>
      )}
      <MembersTable
        context={{
          roles, roleName, locationName,
          open: (item, button) => {
            memberButton.current = button;
            setMember(item);
          },
        }}
        refreshKey={refreshKey}
        selection={{
          // Owners stay protected from non-owners, and nobody disables their own access here.
          isSelectable: (item) => item.id !== user.id && mayManage(item),
          renderActions: ({ count, selection, query, bulkAvailable }) =>
            !bulkAvailable ? <span>Bulk actions unavailable. Contact your administrator.</span>
              : query.lifecycle === "all" ? <span>Choose Active or Disabled to change access.</span>
                : (
                  <Button
                    size="sm" kind="ghost"
                    onClick={() => setOperation({
                      action: query.lifecycle === "archived" ? "enable" : "disable",
                      label: query.lifecycle === "archived" ? "Enable access to" : "Disable access to",
                      count,
                      selection,
                    })}
                  >{query.lifecycle === "archived" ? "Enable access" : "Disable access"}</Button>
                ),
        }}
      />
      {member && (
        <StaffMemberDialog
          key={member.id}
          member={member}
          user={user}
          roles={roles.filter((role) => actorIsOwner || !isOwnerRole(role.slug, roles))}
          roleName={roleName}
          locations={locations}
          locationName={locationName}
          editable={mayManage(member) && optionsReady}
          onClose={() => {
            setMember(null);
            requestAnimationFrame(() => memberButton.current?.focus());
          }}
          onChanged={(updated, message) => {
            setMember(updated);
            if (updated.id === user.id) void refreshUser();
            changed(message);
          }}
        />
      )}
      {operation && (
        <WorkspaceBulkDialog
          resource="users" operation={operation} fields={[]}
          onClose={() => setOperation(null)} onComplete={changed}
        />
      )}
    </>
  );
}
