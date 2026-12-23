// Setting llama.cpp up (local-models.md section 13F.9, api.md): the machine, the dry run, the owner's apply, rollback and remove.
import { api } from "../../api";

export interface ForeignServer {
  pid: number;
  program: string;
  ports: number[];
  unit: string | null;
  scope: string | null;
  children: number;
  /** The command the owner runs to stop it, as text. KAgent never runs it. */
  stop: string;
  vramMb?: number | null;
}

export interface BuildRef {
  tag: string;
  backend: string;
  installedAt?: string;
}

export interface SetupReport {
  build: { tag: string; backend: string };
  router: { state: string; why?: string } | null;
  loadTest: { result: "passed" | "failed" | "skipped"; model: string | null; why: string | null } | null;
  routerAtStart: boolean;
  note: string | null;
}

/** `GET /api/local-models/runtime`. */
export interface RuntimeView {
  backend: string | null;
  why: string | null;
  stop: string | null;
  active: BuildRef | null;
  previous: BuildRef | null;
  recordError: string | null;
  source: string | null;
  path: string | null;
  folder: string;
  phase: "idle" | "downloading" | "installing" | "failed";
  /** Why the last setup failed (text), while the phase is `failed`. */
  error?: string | null;
  report: SetupReport | null;
  foreign: ForeignServer[];
  units: { unit: string; scope: string; running: boolean }[];
}

/** `GET /api/local-models/runtime/setup?tag=`: the dry run. */
export interface SetupPlan {
  tag: string;
  pinned: boolean;
  digestNote: string | null;
  backend: string | null;
  why: string | null;
  stop: string | null;
  assets: { name: string; size: number; sizeMb: number; sha256: string }[];
  host: string;
  folder: string | null;
  staging?: string;
  diskNeededMb: number | null;
  diskFreeMb: number | null;
  writes: string[];
  foreign: ForeignServer[];
  foreignNote: string | null;
  /** Words about the graphics memory another server holds and the load test (null when none is held). */
  loadTestNote?: string | null;
  foreignHeldMb?: number;
  graphicsFreeMb?: number | null;
  active: { tag: string; backend: string } | null;
  planId: string | null;
}

export const setupApi = {
  runtime: () => api.get<RuntimeView>("/api/local-models/runtime"),
  plan: (tag?: string) => api.get<SetupPlan>(`/api/local-models/runtime/setup${tag ? `?tag=${encodeURIComponent(tag)}` : ""}`),
  /** The body is the plan's id and the owner's tick, nothing else. */
  apply: (planId: string, routerAtStart: boolean) => api.post<void>("/api/local-models/runtime/setup", { planId, routerAtStart }),
  rollback: () => api.post<unknown>("/api/local-models/runtime/rollback"),
  remove: () => api.del<void>("/api/local-models/runtime"),
};
