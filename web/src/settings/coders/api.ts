// Coding agents (coders.md sections 5 and 6; api.md section 6): the tools with their state, the shipped profiles and the Test.
// The settings are saved through `PUT /api/settings` like every section.
import { api } from "../../api";

/** `installed`, `not_installed` (with the link), `not_supported` (its help lacks an option the adapter uses), or Codex until S36. */
export type ToolStateWord = "installed" | "not_installed" | "not_supported" | "comes_with_s36";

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
  source: "builtin" | "user";
  tool: CoderToolView["tool"];
  mode: "plan" | "edit";
  skipPermissions: boolean;
  model: string;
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
}

export const codersApi = {
  list: () => api.get<CodersView>("/api/coders"),
  test: (tool: string, run: boolean) => api.post<CoderTestResult>("/api/coders/test", { tool, run }),
};
