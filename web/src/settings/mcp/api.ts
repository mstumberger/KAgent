// The MCP servers (mcp-client.md; api.md section 14). The types and the client of Settings -> MCP servers.
import { api } from "../../api";

export type ServerState = "off" | "idle" | "starting" | "running" | "failed";

export interface McpTool {
  /** The server's own name of the tool. */
  name: string;
  /** `mcp__<server>__<tool>`: what the model calls it. */
  fullName: string;
  description: string;
  /** Effective: the owner's switch, and not changed since he switched it on. */
  enabled: boolean;
  readOnly: boolean;
  /** What the server says about itself: shown, never trusted. */
  readOnlyHint: boolean | null;
  destructiveHint: boolean | null;
  /** The description is not the one the owner accepted. */
  changed: boolean;
  acceptedDescription: string;
  /** Why the tool cannot be offered at all. */
  refused: string | null;
}

export interface McpServer {
  name: string;
  command: string;
  args: string[];
  /** The names only: the values are never sent back. */
  env: string[];
  cwd: string;
  enabled: boolean;
  state: ServerState;
  error: string | null;
  tools: McpTool[];
  log: string[];
}

export interface McpView {
  enabled: boolean;
  /** Why `mcp.json` could not be read, when it could not. */
  error: string | null;
  servers: McpServer[];
}

export interface NewServer {
  name: string;
  command: string;
  args: string[];
  env: Record<string, string>;
  cwd: string;
}

const server = (name: string) => `/api/mcp/servers/${encodeURIComponent(name)}`;

export const mcpApi = {
  view: () => api.get<McpView>("/api/mcp"),
  add: (body: NewServer) => api.post<McpView>("/api/mcp/servers", body),
  setEnabled: (name: string, enabled: boolean) => api.put<McpView>(server(name), { enabled }),
  remove: (name: string) => api.del<void>(server(name)),
  restart: (name: string) => api.post<{ ok: boolean; error: string | null; view: McpView }>(`${server(name)}/restart`),
  setTool: (name: string, tool: string, body: { enabled?: boolean; readOnly?: boolean }) => api.put<McpView>(`${server(name)}/tools/${encodeURIComponent(tool)}`, body),
  /** The master switch lives in the settings (`mcp.enabled`). */
  setMaster: (enabled: boolean) => api.put<unknown>("/api/settings", { mcp: { enabled } }),
};

/** The lines of the form: `NAME=value`, one per line; a line that is not one is returned as the problem. */
export function parseEnv(text: string): { env: Record<string, string>; problem: string } {
  const env: Record<string, string> = {};
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const eq = line.indexOf("=");
    const name = eq > 0 ? line.slice(0, eq).trim() : "";
    if (!/^[A-Z_][A-Z0-9_]*$/.test(name)) return { env, problem: `"${line.slice(0, 40)}" is not NAME=value (capital letters, digits and _)` };
    env[name] = line.slice(eq + 1);
  }
  return { env, problem: "" };
}

const SERVER_NAME = /^[a-z][a-z0-9-]{0,19}$/;

/** What the form checks before it asks; the daemon checks again. */
export function problemOf(name: string, command: string, envText: string): string {
  if (!SERVER_NAME.test(name)) return "The name is 1 to 20 characters: a lower case letter, then lower case letters, digits and hyphens.";
  if (!command.trim()) return "Give the command.";
  return parseEnv(envText).problem;
}

