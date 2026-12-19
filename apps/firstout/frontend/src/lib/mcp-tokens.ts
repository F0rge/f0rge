import { apiFetch } from "./api";
import type { components } from "./generated/api-schema";

export const MCP_TOKEN_EXPIRY_DAYS = [7, 30, 90] as const;
export const MCP_TOKEN_NAME_LIMIT = 80;
export type McpTokenExpiryDays = typeof MCP_TOKEN_EXPIRY_DAYS[number];

type Schema = components["schemas"];
export type McpToken = Schema["McpTokenResponse"];
export type McpTokenActivity = Schema["McpTokenActivityResponse"];
export type McpTokenDirectory = Schema["McpAccessResponse"];
type IssuedToken = Schema["McpTokenIssued"];

export const listMcpTokens = () => apiFetch<McpTokenDirectory>("/mcp-tokens", { cache: "no-store" });

export const generateMcpToken = (name: string, expiresInDays: McpTokenExpiryDays) =>
  apiFetch<IssuedToken>("/mcp-tokens", {
    method: "POST",
    body: JSON.stringify({ name, expires_in_days: expiresInDays }),
  });

export const rotateMcpToken = ({ id, version }: Pick<McpToken, "id" | "version">) =>
  apiFetch<IssuedToken>("/mcp-tokens/" + encodeURIComponent(id) + "/rotate", {
    method: "POST",
    body: JSON.stringify({ version }),
  });

export const revokeMcpToken = (id: string) =>
  apiFetch<void>("/mcp-tokens/" + encodeURIComponent(id), { method: "DELETE" });
