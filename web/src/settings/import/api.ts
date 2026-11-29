// Import from other agents (import.md; api.md section 14): the types and the client of Settings -> Import.
import { api } from "../../api";

export type SourceId = "claude" | "zcode";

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

export const importApi = {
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
