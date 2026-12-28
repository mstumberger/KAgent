// Evaluation sets and backtests (workflows.md section 32): the types and the client. Facts only; a value that was not reported is null.
import { api } from "../../../api";
import type { Limits, PendingCheck } from "../api";

export interface SetRow {
  name: string;
  revision: number;
  runs: number;
  note: string;
}

export interface SetRevision {
  name: string;
  revision: number;
  createdAt: string;
  note: string;
  runs: { run: string; workflow: string; base: string }[];
}

export interface SetDetail {
  name: string;
  revisions: SetRevision[];
  checkoutBytes: number | null;
  freeGb: number | null;
  minFreeGb: number;
}

export interface Variant {
  models: { implementer?: string; reviewer?: string };
  profiles: { implementer?: string; reviewer?: string };
}

export interface Item {
  source: string;
  replay: string | null;
  state: "queued" | "running" | "done" | "unavailable" | "failed" | "stopped";
  why: string;
  kept: string[];
}

export interface Backtest {
  id: string;
  set: string;
  revision: number;
  /** The owner deleted the set after this backtest ended. */
  setDeleted?: boolean;
  variant: Variant;
  state: "running" | "awaiting_checks" | "waiting_disk" | "halted" | "done" | "stopped";
  items: Item[];
  disk: { freeGb: number | null; needGb: number } | null;
  pendingChecks: PendingCheck[];
  reason: string;
  createdAt: string;
}

export interface Numbers {
  outcome: string | null;
  rounds: number | null;
  firstPass: number | null;
  checksFailed: number | null;
  attempts: number | null;
  requests: number | null;
  tokens: number | null;
  seconds: number | null;
}

export interface Line {
  source: string;
  replay: string | null;
  task: string;
  role: string;
  before: Numbers;
  after: Numbers;
}

export type Metric = Exclude<keyof Numbers, "outcome">;

export interface Total {
  role: string;
  metric: Metric;
  before: number | null;
  after: number | null;
  pairs: number;
  missing: number;
  tooFew: boolean;
}

export interface Detail {
  backtest: Backtest;
  facts: { lines: Line[]; totals: Total[] };
  titles: Record<string, string>;
  minSamples: number;
}

export interface StartBody {
  set: string;
  revision?: number;
  variant: Variant;
  budget: Limits;
  removeWorktrees: boolean;
}

const enc = encodeURIComponent;

export const backtestApi = {
  sets: () => api.get<{ sets: SetRow[] }>("/api/evalsets"),
  set: (name: string) => api.get<SetDetail>(`/api/evalsets/${enc(name)}`),
  createSet: (name: string, add: string[]) => api.post<SetRevision>("/api/evalsets", { name, add }),
  revise: (name: string, body: { add?: string[]; remove?: string[] }) => api.post<SetRevision>(`/api/evalsets/${enc(name)}/revisions`, body),
  deleteSet: (name: string) => api.del<{ ok: boolean }>(`/api/evalsets/${enc(name)}`),
  list: () => api.get<{ backtests: Backtest[] }>("/api/backtests"),
  get: (id: string) => api.get<Detail>(`/api/backtests/${enc(id)}`),
  start: (body: StartBody) => api.post<Detail>("/api/backtests", body),
  stop: (id: string) => api.post<Detail>(`/api/backtests/${enc(id)}/stop`, {}),
  resume: (id: string) => api.post<Detail>(`/api/backtests/${enc(id)}/continue`, {}),
  approve: (id: string, hashes: string[]) => api.post<Detail>(`/api/backtests/${enc(id)}/checks/approve`, { hashes }),
};

export const STATE_WORD: Record<Backtest["state"], string> = {
  running: "running",
  awaiting_checks: "waiting for check approval",
  waiting_disk: "waiting for free disk space",
  halted: "waiting for Continue",
  done: "done",
  stopped: "stopped",
};

export const variantWords = (v: Variant): string =>
  (["implementer", "reviewer"] as const)
    .flatMap((r) => [v.profiles[r] ? `${r}: profile ${v.profiles[r]}` : "", v.models[r] ? `${r}: model ${v.models[r]}` : ""])
    .filter(Boolean)
    .join(", ");
