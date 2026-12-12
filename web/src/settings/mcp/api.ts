// The MCP servers (mcp-client.md; api.md section 14). The types and the client of Settings -> MCP servers.
import { api } from "../../api";

export type ServerState = "off" | "idle" | "starting" | "running" | "failed" | "sign-in";

/** The sign-in of a server at an address (mcp-client.md section 9.2): never a token, never the browser's address. */
export interface OAuthView {
  state: "signed-in" | "sign-in" | "waiting";
  /** Unix seconds: when the access token expires. */
  until: number | null;
  /** A refresh token is kept: the token renews itself. */
  renews: boolean;
  /** A renewal was refused: "sign in again". */
  again: boolean;
  authOrigin: string | null;
  scopes: string[];
  /** Unix seconds: when the waiting listener closes. */
  endsAt: number | null;
}

/** What the start of a sign-in answers (mcp-client.md section 9.11). */
export type SignInStep =
  | { step: "confirm"; sentence: string; mcpOrigin: string; origins: string[]; authOrigin: string; tokenOrigin: string | null; scopes: string[]; localHosts: string[] }
  | { step: "client"; redirect: string; authOrigin: string }
  | { step: "browser"; url: string; endsAt: number };

export interface SignInEnd {
  state: "signed-in" | "failed" | "cancelled" | "timed-out" | "waiting" | "none";
  error: string | null;
}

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
  /** `http`: a server at an address. Older answers have no type: a program. */
  type?: "stdio" | "http";
  url?: string;
  /** The header NAMES only: a value is never sent back. */
  headers?: string[];
  local?: boolean;
  /** `oauth`: the server is signed in to (mcp-client.md section 9). */
  auth?: "oauth" | "headers";
  /** The sign-in, for a server signed in to or one that asks for it; null otherwise. */
  oauth?: OAuthView | null;
  /** The optional GET stream of a server at an address (mcp-client.md section 8.7); null for a program or a server that is not running. */
  changeStream?: "connecting" | "open" | "none" | "ended" | null;
  changeStreamNote?: string | null;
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

/** A server at an address (mcp-client.md section 8). */
export interface NewRemote {
  name: string;
  type: "http";
  url: string;
  headers: Record<string, string>;
  local: boolean;
  /** `oauth`: no header rows; the owner signs in after saving. */
  auth?: "oauth";
}

export interface TestResult {
  ok: boolean;
  error: string | null;
  transport?: string;
  serverName?: string;
  serverVersion?: string;
  tools?: number;
}

export interface PastedServer {
  original: string;
  name: string;
  suggestedName: string | null;
  type: "stdio" | "http";
  url: string;
  command: string;
  args: string[];
  local: boolean;
  headers: string[];
  env: string[];
  placeholders: string[];
  ignored: string[];
  problems: string[];
}

export interface PastePreview {
  ok: boolean;
  servers: PastedServer[];
}

export interface BulkChange {
  name: string;
  action: "enable" | "disable";
  description: string;
  readOnlyHint: boolean | null;
}

export type BulkWhich = "all" | "read-only-hinted";

const server = (name: string) => `/api/mcp/servers/${encodeURIComponent(name)}`;

export const mcpApi = {
  view: () => api.get<McpView>("/api/mcp"),
  add: (body: NewServer | NewRemote) => api.post<McpView>("/api/mcp/servers", body),
  test: (body: NewRemote | { name: string }) => api.post<TestResult>("/api/mcp/test", body),
  paste: (text: string, rename: Record<string, string>) => api.post<PastePreview>("/api/mcp/paste", { text, rename }),
  pasteConfirm: (text: string, rename: Record<string, string>) => api.post<{ added: string[]; view: McpView }>("/api/mcp/paste", { text, confirm: true, rename }),
  bulk: (name: string, enable: BulkWhich, dryRun: boolean) => api.post<{ changed: BulkChange[]; view: McpView }>(`${server(name)}/tools`, { enable, dryRun }),
  setEnabled: (name: string, enabled: boolean) => api.put<McpView>(server(name), { enabled }),
  remove: (name: string) => api.del<void>(server(name)),
  restart: (name: string) => api.post<{ ok: boolean; error: string | null; view: McpView }>(`${server(name)}/restart`),
  setTool: (name: string, tool: string, body: { enabled?: boolean; readOnly?: boolean }) => api.put<McpView>(`${server(name)}/tools/${encodeURIComponent(tool)}`, body),
  signInStart: (name: string, approve?: { origins: string[]; local: boolean }) => api.post<SignInStep>(`${server(name)}/oauth/start`, approve ? { approve } : {}),
  signInClient: (name: string, clientId: string, clientSecret: string) => api.post<{ ok: boolean }>(`${server(name)}/oauth/client`, clientSecret ? { clientId, clientSecret } : { clientId }),
  signInWait: (name: string, seconds: number) => api.post<SignInEnd>(`${server(name)}/oauth/wait`, { seconds }),
  signInCancel: (name: string) => api.post<{ cancelled: boolean }>(`${server(name)}/oauth/cancel`),
  signOut: (name: string) => api.post<McpView>(`${server(name)}/oauth/logout`),
  /** The master switch lives in the settings (`mcp.enabled`). */
  setMaster: (enabled: boolean) => api.put<unknown>("/api/settings", { mcp: { enabled } }),
  /** The code graph (mcp-client.md section 10): its state, and its setting (`codeGraph`, the owner's only). */
  codeGraph: () => api.get<CodeGraphView>("/api/code-graph"),
  setCodeGraph: (patch: { enabled?: boolean; checkout?: string; allowLinks?: string[] }) => api.put<unknown>("/api/settings", { codeGraph: patch }),
};

/** One project of the code graph (mcp-client.md section 10.7). */
export interface CodeGraphProject {
  folder: string;
  state: "indexed" | "running" | "not approved" | "declined" | "link outside" | "refused" | "failed";
  note: string | null;
}

export interface CodeGraphView {
  enabled: boolean;
  checkout: string;
  allowLinks: string[];
  /** Where `uv` was found on the daemon's PATH; null: not found. */
  uv: string | null;
  checkoutError: string | null;
  projects: CodeGraphProject[];
}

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


const NAME_RULE = /^[a-z][a-z0-9-]{0,19}$/;

/** An address of this machine or a local network (the daemon decides for real; this only ticks the box and says so). */
export function isLocalAddress(raw: string): boolean {
  let host = "";
  try {
    host = new URL(raw.trim()).hostname.toLowerCase();
  } catch {
    return false;
  }
  host = host.replace(/^\[|\]$/g, "");
  if (host === "localhost" || /\.(localhost|local|internal)$/.test(host)) return true;
  const v4 = host.match(/^(\d+)\.(\d+)\.(\d+)\.(\d+)$/);
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])];
    return a === 127 || a === 10 || a === 0 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254) || (a === 100 && b >= 64 && b <= 127);
  }
  return host === "::1" || host === "::" || /^f[cd][0-9a-f]{2}:/.test(host) || /^fe[89ab][0-9a-f]:/.test(host);
}

/** What the form of an address checks before it asks; the daemon checks again. */
export function remoteProblem(name: string, url: string, rows: { name: string; value: string }[]): string {
  if (!NAME_RULE.test(name)) return "The name is 1 to 20 characters: a lower case letter, then lower case letters, digits and hyphens.";
  if (!/^https?:\/\//i.test(url.trim())) return "The address starts with https:// (http:// only for this computer).";
  const used = rows.filter((r) => r.name.trim() || r.value);
  for (const r of used) {
    if (!/^[A-Za-z0-9!#$%&'*+.^_`|~-]+$/.test(r.name.trim())) return `"${r.name.trim().slice(0, 30)}" is not a header name.`;
    if (!r.value) return `Give the value of ${r.name.trim()}.`;
  }
  return "";
}

/** The entry in the usual shape, with `<token>` in place of every secret (nothing secret is in the view). */
export function asJson(s: McpServer): string {
  const headers = Object.fromEntries((s.headers ?? []).map((h) => [h, "<token>"]));
  // A server signed in to has no secret of its own in the entry: its sign-in is done again where the entry is pasted.
  const entry =
    s.type === "http"
      ? s.auth === "oauth" && !s.headers?.length
        ? { type: "http", url: s.url ?? "" }
        : { type: "http", url: s.url ?? "", headers }
      : { command: s.command, args: s.args, env: Object.fromEntries(s.env.map((n) => [n, "<token>"])) };
  return JSON.stringify({ mcpServers: { [s.name]: entry } }, null, 2);
}
