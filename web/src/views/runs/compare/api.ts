// The comparison routes (workflows.md section 22, api.md section 13): the types and the client. Facts only: no winner, score, rank or price.
import { api } from "../../../api";
import type { Finding, Limits, PendingCheck, RunState, Totals } from "../api";

export interface WorkerSpec {
  kind: "subagent" | "coder";
  profile: string;
  model?: string;
}

export interface Lines {
  files: number;
  added: number;
  removed: number;
}

export interface CandidateFacts {
  label: string;
  state: "queued" | "started" | "stopped" | "failed";
  reason: string;
  run: string | null;
  runState: RunState | null;
  taskState: string | null;
  done: boolean;
  accepted: boolean;
  rounds: number;
  verdict: "pass" | "changes" | null;
  /** The reviewer's words: text only. */
  findings: Finding[];
  checks: { run: number; passed: number; failed: number; commit: string; lines: { name: string; required: boolean; outcome: string }[] } | null;
  branch: string | null;
  lines: Lines | null;
  usage: Totals;
  taskUsage: Totals;
  parks: { limit: number; budget: number; stall: number };
  waiting: string | null;
  error: string;
  /** The mapping: only when asked for (`reveal`). */
  worker?: WorkerSpec;
}

export interface Comparison {
  id: string;
  project: string;
  workflow: string;
  title: string;
  goal: string;
  state: "awaiting_checks" | "running" | "done" | "stopped";
  reason: string;
  base: { branch: string; sha: string; dirty: boolean };
  budget: Limits;
  kept: string | null;
  halted: boolean;
  pendingChecks: PendingCheck[];
  candidates: CandidateFacts[];
  createdAt: string;
}

export interface ComparisonRow {
  id: string;
  title: string;
  project: string;
  workflow: string;
  state: Comparison["state"];
  kept: string | null;
  candidates: { label: string; state: string; run: string | null }[];
  createdAt: string;
}

export interface StartBody {
  workflow: string;
  project: string;
  goal: string;
  budget: Limits;
  workers: WorkerSpec[];
}

/** One amount of an estimate: known, free (a model on this machine) or unknown with its reason. Never a guess shown as a number. */
export type Amount = { state: "known"; micro: number; currency: string } | { state: "free" } | { state: "unknown"; reason: string };

export interface EstimatePart {
  role: string;
  model: string;
  runs: number;
  few: boolean;
  inputTokens: number | null;
  outputTokens: number | null;
  cost: Amount;
}

export interface Estimate {
  workflow: string;
  candidates: { worker: WorkerSpec; parts: EstimatePart[]; total: Amount }[];
  total: Amount;
  basis: string;
}

const enc = encodeURIComponent;

export const compareApi = {
  list: () => api.get<{ comparisons: ComparisonRow[] }>("/api/compare"),
  get: (id: string, reveal: boolean) => api.get<Comparison>(`/api/compare/${enc(id)}${reveal ? "?reveal=1" : ""}`),
  estimate: (body: { workflow: string; workers: WorkerSpec[] }) => api.post<Estimate>("/api/compare/estimate", body),
  start: (body: StartBody) => api.post<Comparison>("/api/compare", body),
  stop: (id: string) => api.post<Comparison>(`/api/compare/${enc(id)}/stop`, {}),
  resume: (id: string) => api.post<Comparison>(`/api/compare/${enc(id)}/continue`, {}),
  approve: (id: string, hashes: string[]) => api.post<Comparison>(`/api/compare/${enc(id)}/checks/approve`, { hashes }),
  keep: (id: string, label: string | null) => api.post<Comparison>(`/api/compare/${enc(id)}/keep`, { label }),
  remove: (id: string) => api.del<{ deleted: string }>(`/api/compare/${enc(id)}`),
  cleanup: (id: string) => api.post<{ removed: { label: string; task: string; path: string }[]; kept: { label: string; task: string; path: string; why: string }[] }>(`/api/compare/${enc(id)}/cleanup`, {}),
};

export const STATE_WORD: Record<Comparison["state"], string> = { awaiting_checks: "waiting for check approval", running: "running", done: "done", stopped: "stopped" };

const num = (n: number | null, unit: string) => (n === null ? "not reported" : `${n} ${unit}${n === 1 ? "" : "s"}`);

/** What a candidate's implementers used: facts the engine counted; null is "not reported", never 0. No money. */
export function usageCells(u: Totals): { requests: string; tokens: string; minutes: string } {
  return {
    requests: num(u.requests, "request"),
    tokens: u.inputTokens === null && u.outputTokens === null ? "not reported" : `${u.inputTokens ?? 0} in / ${u.outputTokens ?? 0} out`,
    minutes: u.seconds > 0 ? `${(u.seconds / 60).toFixed(1)} min` : "0 min",
  };
}

/** An amount as the page says it: "about 3.00 USD" for a known one, "free (runs on this machine)", or "unknown" and why. */
export function amountText(a: Amount): string {
  if (a.state === "free") return "free (a model on this machine)";
  if (a.state === "unknown") return `unknown: ${a.reason}`;
  return `about ${(a.micro / 1_000_000).toFixed(2)} ${a.currency}`;
}
