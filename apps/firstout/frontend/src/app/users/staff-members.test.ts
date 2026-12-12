import { QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";

import type { AuthUser, Role } from "@/lib/api";
import { createQueryClient } from "@/lib/query-client";
import { readWorkspaceQuery, workspaceIdentity } from "@/lib/record-workspace";
import { StaffMembers } from "./staff-members";

const user = vi.hoisted(() => ({
  id: "manager", role: "manager", display_name: "Mia", email: "mia@example.com",
  team: { id: "t", name: "Team" }, permissions: ["users.manage"],
}));
const search = "members.lifecycle=all&tab=members";
vi.mock("next/navigation", () => ({
  usePathname: () => "/users",
  useRouter: () => ({ push() {}, replace() {} }),
  useSearchParams: () => new URLSearchParams(search),
}));
vi.mock("@/lib/auth", () => ({ useAuth: () => ({ loading: false, user, refreshUser() {} }) }));

const roles = [
  { slug: "owner", name: "Owner", is_owner_preset: true },
  { slug: "manager", name: "Store manager", is_owner_preset: false },
] as unknown as Role[];
const member = (id: string, role: string, name: string) => ({
  id, role, display_name: name, email: `${id}@example.com`, is_disabled: false,
  team_id: "t", team: { id: "t", name: "Team" }, default_location_id: null,
});

it("lists members with the factory: prefixed URL, All view, role names and protected rows", () => {
  const client = createQueryClient();
  // Fresh data: the list is current, so only the protected rows are disabled.
  client.setQueryDefaults(["record-workspace"], { staleTime: Infinity });
  const query = readWorkspaceQuery(new URLSearchParams(search), "display_name", "members");
  expect(query.lifecycle).toBe("all");
  client.setQueryData(["record-workspace", workspaceIdentity(user as unknown as AuthUser), "users", query, 0], {
    items: [member("owner", "owner", "Olu"), member("manager", "manager", "Mia"), member("clerk", "manager", "Cas")],
    total: 3, counts: { active: 3, archived: 1 }, revisions: {}, selection_token: null,
    selection_count: 0, selection_ids: [], bulk_available: true,
  });
  const html = renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(StaffMembers, {
    user: user as unknown as AuthUser, roles, locations: [], optionsReady: true, optionsError: null,
    retryOptions() {}, onChanged() {},
  })));
  expect(html).toMatch(/aria-pressed="true">All<span>4<\/span>/);
  expect(html).toContain("Disabled<span>1</span>");
  expect(html).toMatch(/aria-live="polite">3 members/);
  expect(html).toContain("Store manager");
  expect(html).toContain("No default");
  // A non-owner cannot select the owner, and nobody selects themselves.
  expect(html).toMatch(/id="members-select-owner"[^>]*disabled=""|disabled=""[^>]*id="members-select-owner"/);
  expect(html).toMatch(/id="members-select-manager"[^>]*disabled=""|disabled=""[^>]*id="members-select-manager"/);
  expect(html).not.toMatch(/id="members-select-clerk"[^>]*disabled=""|disabled=""[^>]*id="members-select-clerk"/);
});
