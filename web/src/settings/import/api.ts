// Import from other agents (import.md; api.md section 14): the types and the client of Settings -> Import.
import { api } from "../../api";

export type SourceId = "claude" | "zcode" | "copilot";

export interface ProjectScan {
  /** What a request names to choose this folder. */
  key: string;
  folder: string;
  /** False: the folder is the source's folder name read back, a guess. */
  exact: boolean;
  sessions: number;
  bytes: number;
  first: string | null;
  last: string | null;
  isProject: boolean;
}

export interface SourceScan {
  source: SourceId;
  label: string;
  found: boolean;
  error: string | null;
  sessions: number;
  bytes: number;
  first: string | null;
  last: string | null;
  projects: ProjectScan[];
}

export type ResultStatus = "imported" | "updated" | "skipped" | "failed";

export interface SessionResult {
  source: SourceId;
  sourceId: string;
  title: string;
  folder: string | null;
  status: ResultStatus;
  reason: string;
  messages: number;
  badLines: number;
  cutMessages: number;
  /** The conversation in KAgent (the one it would be, for a preview). */
  sessionId: string;
  project: string | null;
}

export interface Job {
  id: string;
  dryRun: boolean;
  source: SourceId;
  state: "running" | "done" | "failed";
  done: number;
  total: number;
  /** Sessions the period, the folders or their kind left out: counted, not listed. */
  filtered: number;
  results: SessionResult[];
  error: string | null;
}

export interface JobRequest {
  source: SourceId;
  since: string;
  projects: string[];
  dryRun: boolean;
  createProjects: boolean;
}

/** One MCP server at an address found in another agent's files (import.md section 8). Names only: no value is ever in it. */
export interface McpOffer {
  key: string;
  agent: string;
  where: string;
  original: string;
  /** The name it would be added with (corrected when the other agent's breaks the rule or exists here). */
  name: string;
  renamed: boolean;
  suggestedName: string | null;
  url: string;
  headers: string[];
  /** A program (ZCode's): the command, its arguments (a secret-looking value dropped), the NAMES of its variables. Added OFF. */
  type?: "stdio" | "http";
  command?: string;
  args?: string[];
  /** Why an argument may hold a secret that is shown in full, and what a variable that changes loading holds. */
  argWarnings?: string[];
  loadEnv?: { name: string; value: string; warning: string }[];
  env?: string[];
  cwd?: string;
  off?: boolean;
  placeholders: { header: string; vars: string[] }[];
  local: boolean;
  needsLocal: boolean;
  ignored: string[];
  problems: string[];
  ok: boolean;
}

export interface McpScan {
  files: { agent: string; path: string; entries: number; error: string | null }[];
  /** Entries that start a program: counted, not offered. */
  programs: number;
  entries: (McpOffer | null)[];
}

/** One Claude Code command offered as a skill (import.md section 9). Text only: nothing of it was run or read. */
export interface CommandOffer {
  key: string;
  name: string;
  agent: string;
  where: string;
  description: string;
  exists: boolean;
  runs: string[];
  refs: string[];
  args: "none" | "mapped" | "positional";
  ignored: { key: string; value: string }[];
}

export interface CommandScan {
  files: { path: string; entries: number; error: string | null }[];
  commands: CommandOffer[];
}

export interface CommandResult {
  imported: string[];
  skipped: { name: string; reason: string }[];
  disabled: string[];
}

/** One instruction file of another agent (import.md section 10). Every text field is text of an untrusted file: shown as text, never markup. */
export interface InstructionFile {
  key: string;
  agent: string;
  agentId: string;
  kind: string;
  /** With `~` for the home. */
  path: string;
  /** The project folder, or null for a file of the user ("all projects"). */
  project: string | null;
  size: number;
  hash: string;
  state: "new" | "same" | "changed";
  importedAs: { name: string; on: string } | null;
  /** Why it cannot be imported (a secret left after masking, not text, empty). */
  refusal: string | null;
  importable: boolean;
  lines?: number;
  /** The first lines of the text as it will be stored (masked, hidden characters visible). */
  preview?: string[];
  refs?: string[];
  ignored?: { key: string; value: string }[];
  appliesTo?: string | null;
  /** Characters that will not be imported. */
  cut?: number;
  secrets?: number;
  hidden?: number;
}

export interface InstructionScan {
  files: InstructionFile[];
  /** Files that were not offered, with the reason. */
  notes: { path: string; reason: string }[];
  /** Imported files that wait for the owner's review, and the most that may wait. */
  waiting: number;
  maxWaiting: number;
}

export interface InstructionResult {
  imported: { name: string; path: string }[];
  skipped: { path: string; reason: string }[];
}

export interface McpChoice {
  key: string;
  name?: string;
  local?: boolean;
  /** Values for the headers that have a placeholder. Sent, never received. */
  values?: Record<string, string>;
}

export const importApi = {
  mcp: () => api.get<McpScan>("/api/import/mcp"),
  mcpCheck: (c: McpChoice) => api.post<McpOffer>("/api/import/mcp", c),
  mcpAdd: (c: McpChoice) => api.post<{ added: string[] }>("/api/import/mcp", { ...c, confirm: true }),
  commands: () => api.get<CommandScan>("/api/import/commands"),
  commandsImport: (keys: string[]) => api.post<CommandResult>("/api/import/commands", { keys }),
  instructions: () => api.get<InstructionScan>("/api/import/instructions"),
  instructionsImport: (files: { key: string; hash: string }[]) => api.post<InstructionResult>("/api/import/instructions", { files }),
  scan: () => api.get<{ sources: SourceScan[] }>("/api/import/scan"),
  start: (body: JobRequest) => api.post<{ id: string }>("/api/import/jobs", body),
  job: (id: string) => api.get<Job>(`/api/import/jobs/${encodeURIComponent(id)}`),
};

export const PERIODS: { value: string; label: string }[] = [
  { value: "7d", label: "Last 7 days" },
  { value: "30d", label: "Last 30 days" },
  { value: "90d", label: "Last 90 days" },
  { value: "all", label: "All time" },
];

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

export function day(iso: string | null): string {
  return iso ? iso.slice(0, 10) : "?";
}

export function range(first: string | null, last: string | null): string {
  return first || last ? `${day(first)} to ${day(last)}` : "no dates";
}

export function counts(results: SessionResult[]): Record<ResultStatus, number> {
  const out: Record<ResultStatus, number> = { imported: 0, updated: 0, skipped: 0, failed: 0 };
  for (const r of results) out[r.status] += 1;
  return out;
}
