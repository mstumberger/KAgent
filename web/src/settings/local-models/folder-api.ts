// The models folder and the Move from the old folder (models-folder.md sections 2, 8 and 9; api.md section 9.1).
import { api } from "../../api";

/** The four states of the folder (models-folder.md section 2). */
export type FolderState = "ready" | "missing" | "changed" | "unsafe";

/** `GET /api/local-models/folder`: `message` is the guard's sentence when the state is not `ready`. */
export interface FolderView {
  path: string;
  state: FolderState;
  message: string | null;
  freeMb: number | null;
}

export type MoveHow = "rename" | "copy";

/** A file the Move would bring under `kagent/` of the folder in use. */
export interface MoveFile {
  from: string;
  to: string;
  sizeBytes: number;
  how: MoveHow;
  kind: string;
  base: string;
}

export interface MoveSkipped {
  path: string;
  why: string;
}

export interface MoveFolderRef {
  path: string;
  state: string;
  message: string | null;
}

export type MoveStep = "planned" | "linking" | "copying" | "copied" | "verified" | "placed" | "duplicate" | "sourceGone" | "recorded" | "skipped" | "failed";
export type MoveRunState = "running" | "done" | "cancelled" | "stopped" | "failed" | "interrupted";

export interface MoveRunFile {
  from: string;
  to: string;
  sizeBytes: number;
  how: MoveHow;
  state: MoveStep;
  why: string | null;
}

/** The last Move (the one running, or the last one that ran). */
export interface MoveRun {
  id: string | null;
  state: MoveRunState;
  startedAt?: string;
  endedAt?: string | null;
  error: string | null;
  current?: { from: string; to: string; sizeBytes: number } | null;
  movedBytes?: number;
  files: MoveRunFile[];
}

/** `GET /api/local-models/folder/move`. */
export interface MovePlan {
  planId: string | null;
  folder: MoveFolderRef;
  previous: MoveFolderRef | null;
  files: MoveFile[];
  skipped: MoveSkipped[];
  totalBytes: number;
  copyBytes: number;
  neededMb: number;
  freeMb: number | null;
  enoughRoom: boolean;
  stopsRouter: boolean;
  /** Why Start would be refused now (the sentence a start gets as 409), or null. */
  busy: string | null;
  run: MoveRun | null;
}

export const folderApi = {
  state: () => api.get<FolderView>("/api/local-models/folder"),
  /** The owner's change: the same checks and effects as a save of `models.dir`; the daemon's refusal comes back as the error's message. */
  change: (path: string) => api.post<FolderView>("/api/local-models/folder", { path }),
  /** The owner's confirm that the folder that is at the path now is the one to use (state `changed`). */
  repin: () => api.post<FolderView>("/api/local-models/folder/repin", { confirm: true }),
};

export const moveApi = {
  plan: () => api.get<MovePlan>("/api/local-models/folder/move"),
  start: (planId: string) => api.post<{ id: string }>("/api/local-models/folder/move", { planId }),
  status: () => api.get<{ run: MoveRun | null }>("/api/local-models/folder/move/status"),
  cancel: () => api.post<void>("/api/local-models/folder/move/cancel"),
};

/** Bytes as a short text: 1.5 GB, 12 MB. */
export function bytes(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}
