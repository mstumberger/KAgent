// The training routes (training.md section 14) and what they answer.
import { api } from "../../api";

export type RunState = "preparing" | "generating" | "validating" | "training" | "evaluating" | "done" | "paused" | "failed" | "cancelled";
export type Stage = "generating" | "validating" | "training" | "evaluating";

export interface BudgetConfig {
  samples: number;
  maxUsd: number | null;
  maxRequests: number | null;
  requestsPerMinute: number;
  concurrency: number;
}

/** A folder of the owner's code in a run (training.md section 18.1). */
export interface CodeFolder {
  folder: string;
  /** The ref of the teacher the owner confirmed this folder for, or null (a confirmation belongs to that teacher only). */
  sendToTeacher: string | null;
}

export interface RunDataset {
  id: string;
  max: number;
}

export interface RunConfig {
  name: string;
  language: "rust";
  sources: string[];
  code: CodeFolder[];
  codeShare: number;
  datasets: RunDataset[];
  teacher: string;
  budget: BudgetConfig;
  student: string;
  when: "now" | "window";
  seed: number;
  tryPipeline: boolean;
}

export interface Counts {
  requests: number;
  generated: number;
  dropped: Record<string, number>;
  accepted: number;
  rejected: number;
  skipped: number;
  rejections: Record<string, number>;
  train: number;
  heldout: number;
  trainAccepted: number;
  heldoutAccepted: number;
  evaluated: number;
  toEvaluate: number;
  fromCode: number;
  imported: number;
}

export interface Pause {
  kind: string;
  message: string;
}

export interface ModelResult {
  dir: string;
  gguf: string;
  ollamaName: string | null;
  offered: boolean;
  reasons: string[];
}

export interface RunSummary {
  id: string;
  name: string;
  version: number;
  label: string;
  state: RunState;
  stage: Stage | null;
  pause: Pause | null;
  error: string | null;
  teacher: string;
  student: string;
  tryPipeline: boolean;
  counts: Counts;
  spend: { usd: number; unpriced: number };
  createdAt: string;
  updatedAt: string;
  model: ModelResult | null;
  going: boolean;
}

export interface Tally {
  n: number;
  base: number;
  trained: number;
  baseRate: number;
  trainedRate: number;
  changePoints: number;
}

export interface Evaluation {
  heldout: Tally & { perConcept: { concept: string; n: number; base: number; trained: number }[] };
  general: Tally;
  rule: { minTasks: number; marginPoints: number; generalTolerancePoints: number };
  offer: { offered: boolean; reasons: string[] };
  baseModel: string;
}

export interface RunView extends RunSummary {
  config: RunConfig;
  train: { step: number; total: number; loss: number | null; checkpoint: string | null };
  loss: { step: number; loss: number | null }[];
  eval: Evaluation | null;
  log: string[];
  files: { name: string; bytes: number; dir: boolean }[];
  topRejections: { reason: string; count: number }[];
  topDropped: { reason: string; count: number }[];
  sources: RunSources | null;
}

export interface Student {
  student: { id: string; name: string; params: string; needMb: number; downloadGb: number; ggufGb: number; ollama: string; tiny: boolean; note: string };
  fit: "fits" | "tight" | "tooBig" | "noCard";
  offered: boolean;
  fitNote: string;
}

export interface Overview {
  settings: { defaultTeacher: string; windowFrom: string; windowTo: string; requireClippy: boolean; maxFileKb: number; allowUnknownLicence: boolean };
  window: { from: string; to: string };
  validator: {
    available: boolean;
    sandbox: { mechanism: string | null; scope: boolean; tried: { name: string; ok: boolean; why: string }[]; missing: string | null };
    cargo: { path: string; clippy: boolean } | null;
    cargoMissing: string | null;
    requireClippy: boolean;
  };
  taxonomy: { language: string; label: string; concepts: { id: string; name: string; group: string }[]; taskTypes: { id: string; testable: boolean }[]; difficulties: string[]; domains: number } | null;
  students: Student[];
  env: { state: "none" | "running" | "ready" | "failed"; packages: string[]; from: string[]; sizeGb: number; error: string | null; tail: string[]; needs: string };
  card: { loaded: string[]; vramTotalMb: number | null; vramFreeMb: number | null; now: string; inWindow: boolean };
  runs: RunSummary[];
  going: string | null;
}

export interface TeacherInfo {
  teacher: { modelRef: string; name: string; tools: boolean; local: boolean; onThisMachine: boolean };
  priced: boolean;
  terms: string | null;
}

export interface Estimate {
  estimate: { requests: number; costUsd: number | null; minutes: { generate: number; validate: number; train: number; evaluate: number; total: number }; diskGb: number; notes: string[] };
  problems: string[];
  terms: string | null;
}

/** What a folder of the owner's code gives, left out by reason (training.md section 18.3). */
export interface LeftOut {
  name: number;
  ignored: number;
  link: number;
  unreadable: number;
  size: number;
  binary: number;
  secret: number;
}

export interface CodePreview {
  folder: string;
  tracked: number;
  /** The files that can be used; `files` names at most 200 of them. */
  usable: number;
  /** Files not read: enough usable ones were found before them. */
  notRead: number;
  files: string[];
  leftOut: LeftOut;
}

/** A dataset on disk of the registry (training.md section 18.4). */
export interface Dataset {
  id: string;
  name: string;
  path: string;
  /** Each data file, relative to the dataset's folder, with its SHA-256. */
  files: { rel: string; sha256: string }[];
  rows: number;
  sha256: string;
  licence: string | null;
  licenceFrom: string | null;
  origin: "disk" | "download" | "hub";
  addedAt: string;
}

export interface Licence {
  id: string;
  name: string;
}

/** `sources.json` of a run. */
export interface RunSources {
  code: { folder: string; tracked: number; files: number; leftOut: LeftOut; sentTo: string | null }[];
  datasets: { id: string; name: string; path: string; sha256: string; rows: number; licence: string | null; licenceFrom: string | null }[];
}

export const trainingApi = {
  overview: () => api.get<Overview>("/api/training"),
  teacher: (ref: string) => api.get<TeacherInfo>(`/api/training/teacher?ref=${encodeURIComponent(ref)}`),
  estimate: (config: RunConfig) => api.post<Estimate>("/api/training/estimate", { config }),
  start: (config: RunConfig) => api.post<{ run: RunView }>("/api/training/runs", { config }),
  run: (id: string) => api.get<{ run: RunView }>(`/api/training/runs/${id}`),
  pause: (id: string) => api.post<unknown>(`/api/training/runs/${id}/pause`),
  resume: (id: string, budget?: BudgetConfig) => api.post<{ run: RunView }>(`/api/training/runs/${id}/resume`, budget ? { budget } : {}),
  cancel: (id: string) => api.post<unknown>(`/api/training/runs/${id}/cancel`),
  remove: (id: string) => api.del<unknown>(`/api/training/runs/${id}`),
  use: (id: string, job: string) => api.post<{ job: string; model: string }>(`/api/training/runs/${id}/use`, { job }),
  setupEnv: () => api.post<unknown>("/api/training/env/setup"),
  cancelEnv: () => api.del<unknown>("/api/training/env/setup"),
  previewCode: (folder: string) => api.post<CodePreview>("/api/training/code/preview", { folder }),
  datasets: () => api.get<{ datasets: Dataset[]; licences: Licence[] }>("/api/training/datasets"),
  addDataset: (path: string, licence: string | null) => api.post<{ dataset: Dataset }>("/api/training/datasets", licence ? { path, licence } : { path }),
  removeDataset: (id: string) => api.del<unknown>(`/api/training/datasets/${id}`),
};

/** A state as the words of the page. */
export function stateWord(r: Pick<RunSummary, "state" | "pause">): string {
  if (r.state === "paused" && r.pause) {
    const k = r.pause.kind;
    return k === "window" ? "waiting for the night" : k === "card" ? "waiting for the card" : k.startsWith("budget") ? "paused at its cap" : k === "environment" ? "needs the environment" : k === "sandbox" ? "needs a sandbox" : "paused";
  }
  return r.state;
}

/** Minutes as "1 h 20 min". */
export function minutes(m: number): string {
  if (m < 60) return `${Math.round(m)} min`;
  return `${Math.floor(m / 60)} h ${Math.round(m % 60)} min`;
}
