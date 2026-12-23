// Moving an Ollama install to llama.cpp (local-models.md section 13D, api.md section 9.1): the preview, the run and what it did.
import { api } from "../../api";

export type MigrateAction = "link" | "copyIfAllowed" | "alreadyInLibrary" | "alreadyMigrated" | "skip";

export interface MigrateModel {
  name: string;
  digest: string;
  sizeMb: number;
  kind: "chat" | "vision" | "embedding" | "unknown";
  action: MigrateAction;
  reason: string | null;
  target: string | null;
  presetId: string | null;
  projector: "separate" | "none" | "maybeMerged";
  chatTemplate: boolean;
  split: number;
}

export interface MigrateRef {
  at: string;
  old: string;
  new: string | null;
  why: string;
}

/** `GET /api/local-models/migrate?folder=`: the dry run; it reads only. */
export interface MigratePreview {
  planId: string;
  ollamaFolder: string | null;
  folderFound: boolean;
  candidates: string[];
  ollamaRunning: boolean;
  router: { installed?: boolean; providerId?: string };
  models: MigrateModel[];
  refs: MigrateRef[];
  projectRules: { folder: string; providers: string[]; add: string }[];
  providers: { id: string; name: string; local: boolean; enabled: boolean; disableAfter: boolean; keptBy: string[] }[];
  ownerValues: { ref: string; model: string; values: Record<string, unknown> }[];
  notes: string[];
  diskNeededMb: number;
  freeMb: number | null;
}

export type RunState = "running" | "filesOnly" | "waiting" | "done" | "failed" | "cancelled" | "interrupted" | "undoing" | "undone";

export interface RunReport {
  models: { name: string; target: string | null; how: "link" | "copy" | null; presetId: string | null; loaded: boolean | null; result: "moved" | "kept" | "failed" | "skipped"; reason: string | null }[];
  refs: { at: string; old: string; new: string | null; result: "rewritten" | "kept" | "left"; why: string }[];
  projectRules: { folder: string; added: string | null }[];
  providers: { id: string; disabled: boolean; keptBy: string[] }[];
  restore: string[];
  undo?: { kind: string; what: unknown; result: "undone" | "left"; why?: string }[];
}

export interface MigrateRun {
  id: string;
  state: RunState;
  step: string;
  startedAt: string;
  endedAt: string | null;
  folder: string;
  copy: boolean;
  /** The kind of the last attempt: after a failed or interrupted `undo` only Undo again is offered, never Continue. */
  attempt?: "apply" | "continue" | "undo";
  progress: { model: string; doneBytes: number; totalBytes: number } | null;
  error: string | null;
  report: RunReport | null;
  backup: { path: string; present: boolean };
  newest: boolean;
}

export const migrateApi = {
  preview: (folder?: string) => api.get<MigratePreview>(`/api/local-models/migrate${folder ? `?folder=${encodeURIComponent(folder)}` : ""}`),
  apply: (planId: string, copy: boolean, folder?: string) => api.post<{ id: string }>("/api/local-models/migrate", { planId, copy, ...(folder ? { folder } : {}) }),
  runs: () => api.get<{ runs: MigrateRun[] }>("/api/local-models/migrate/runs"),
  cancel: (id: string) => api.post<void>(`/api/local-models/migrate/${encodeURIComponent(id)}/cancel`),
  resume: (id: string) => api.post<{ id: string }>(`/api/local-models/migrate/${encodeURIComponent(id)}/continue`),
  undo: (id: string, deleteLastCopy: boolean) => api.post<{ id: string }>(`/api/local-models/migrate/${encodeURIComponent(id)}/undo`, { deleteLastCopy }),
  deleteBackup: (id: string) => api.del<void>(`/api/local-models/migrate/${encodeURIComponent(id)}/backup`),
};
