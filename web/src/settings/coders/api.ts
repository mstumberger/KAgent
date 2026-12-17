// Coding agents (coders.md sections 5 and 6; api.md section 6): the tools with their state, the profiles (shipped and the owner's) and the Test.
// The settings are saved through `PUT /api/settings` like every section.
import { api } from "../../api";

/** `installed`, `not_installed` (with the link) or `not_supported` (its help lacks an option the adapter uses). */
export type ToolStateWord = "installed" | "not_installed" | "not_supported";

export interface CoderToolView {
  tool: "claude" | "agy" | "opencode" | "codex";
  label: string;
  state: ToolStateWord;
  installed: boolean;
  path: string | null;
  version: string | null;
  installLink: string | null;
  reason: string | null;
}

export interface CoderProfileView {
  name: string;
  description: string;
  builtIn: boolean;
  source: "builtin" | "owner";
  tool: CoderToolView["tool"];
  mode: "plan" | "edit";
  skipPermissions: boolean;
  model: string;
  /** The fixed flags of the tool's table that the profile carries (the owner's only). */
  flags: { flag: string; value?: string }[];
  env: string[];
}

/** What the tool's fixed table lets a profile carry (coders.md section 3.1): nothing else can be typed. */
export interface CoderTable {
  flags: { flag: string; values: string[] }[];
  env: string[];
}

export interface CoderRunView {
  id: string;
  parent: string;
  title: string;
  profile: string;
  tool?: string;
  status: "queued" | "running" | "done" | "failed" | "cancelled";
  startedAt?: string;
  project: string;
}

/** `GET /api/coders`. */
export interface CodersView {
  tools: CoderToolView[];
  profiles: CoderProfileView[];
  invalid: { file: string; reason: string }[];
  tables: Record<CoderToolView["tool"], CoderTable>;
  /** The sentence the owner confirms to make a profile that skips the tool's own checks. */
  skipSentence: string;
  running: CoderRunView[];
  defaultProfile: string;
  timeoutMin: number;
}

/** `POST /api/coders/test`. */
export interface CoderTestResult {
  tool: string;
  installed: boolean;
  path?: string | null;
  version?: string | null;
  state?: ToolStateWord;
  ok?: boolean;
  seconds?: number;
  reply?: string;
  error?: string;
}

/** `settings.coders` (config.md section 11). */
export interface CodersSettings {
  defaultProfile: string;
  timeoutMin: number;
  launchesPerMinute: number;
  loginShell: boolean;
  claudeBinary: string;
  agyBinary: string;
  opencodeBinary: string;
  codexBinary: string;
}

/** The body of `PUT /api/coders/:name` (the profile of the owner). */
export interface CoderProfileBody {
  description: string;
  tool: CoderToolView["tool"];
  mode: "plan" | "edit";
  model: string;
  flags: { flag: string; value?: string }[];
  env: string[];
  skipPermissions: boolean;
  confirmSkip?: string;
  /** A new name for the profile `:name`. */
  rename?: string;
}

/** One conversation a coding tool kept on this machine (coders.md section 7.1). Its title is the tool's text, redacted. */
export interface CoderSessionView {
  tool: "claude" | "codex";
  id: string;
  title: string;
  folder: string | null;
  project: string | null;
  updated: string | null;
  /** The child session of the run of KAgent that made it. */
  kagent: string | null;
  state: "running" | "in use" | "folder gone" | "idle";
}

/** `GET /api/coders/sessions`. */
export interface CoderHistoryView {
  sessions: CoderSessionView[];
  cut: boolean;
  skipped: { file: string; reason: string }[];
}

export const codersApi = {
  list: () => api.get<CodersView>("/api/coders"),
  sessions: () => api.get<CoderHistoryView>("/api/coders/sessions"),
  /** The owner's click only (coders.md section 7.4). */
  terminal: (tool: string, sessionId: string) => api.post<{ ok: boolean; terminal: string }>("/api/coders/terminal", { tool, sessionId }),
  test: (tool: string, run: boolean) => api.post<CoderTestResult>("/api/coders/test", { tool, run }),
  save: (name: string, body: CoderProfileBody) => api.put<CoderProfileView>(`/api/coders/${encodeURIComponent(name)}`, body),
  remove: (name: string) => api.del<{ deleted: string }>(`/api/coders/${encodeURIComponent(name)}`),
};
