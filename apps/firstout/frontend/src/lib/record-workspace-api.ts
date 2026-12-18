import { apiFetch } from "./api";
import type { components, paths } from "./generated/api-schema";

type Schema = components["schemas"];
export type WorkspaceCatalogueRow = Schema["WorkspaceCatalogueRow"];

export type WorkspaceResource =
  paths["/api/v1/record-workspaces/{resource}/query"]["post"]["parameters"]["path"]["resource"];
export type WorkspaceValue = string | number | boolean | null;
export type WorkspaceOperator = Schema["WorkspaceFilter"]["operator"];
export interface WorkspaceFilter {
  field: string;
  operator: WorkspaceOperator;
  value: WorkspaceValue;
}
export interface WorkspaceQuery {
  include_items?: boolean;
  projection?: "catalogue";
  q: string;
  lifecycle: "active" | "archived" | "all";
  match: "all" | "any";
  filters: WorkspaceFilter[];
  sort: { field: string; direction: "asc" | "desc" };
  limit: number;
  offset: number;
}
export type WorkspacePage<T> = Omit<Schema["WorkspaceQueryResponse"], "items"> & { items: T[] };
export type WorkspaceAction = Schema["WorkspacePreflight"]["action"];
export interface WorkspaceSelection {
  ids?: string[];
  selection_token?: string;
  excluded_ids?: string[];
  revisions?: Record<string, string>;
}
export interface WorkspacePreflightRequest extends WorkspaceSelection {
  action: WorkspaceAction;
  patch?: Record<string, WorkspaceValue>;
}
export type WorkspacePreflight = Schema["WorkspacePreflightResponse"];
export type WorkspaceExecution = Schema["WorkspaceExecuteResponse"];

export function queryWorkspace<T>(
  resource: WorkspaceResource,
  query: WorkspaceQuery,
  signal?: AbortSignal,
): Promise<WorkspacePage<T>> {
  return apiFetch(`/record-workspaces/${resource}/query`, {
    method: "POST",
    body: JSON.stringify(query),
    signal,
  });
}
export function preflightWorkspace(
  resource: WorkspaceResource,
  request: WorkspacePreflightRequest,
): Promise<WorkspacePreflight> {
  return apiFetch(`/record-workspaces/${resource}/preflight`, {
    method: "POST",
    body: JSON.stringify(request),
  });
}
export function executeWorkspace(
  resource: WorkspaceResource,
  preflight_token: string,
  request_id: string,
): Promise<WorkspaceExecution> {
  return apiFetch(`/record-workspaces/${resource}/execute`, {
    method: "POST",
    body: JSON.stringify({ preflight_token, request_id }),
  });
}
