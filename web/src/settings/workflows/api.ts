// The workflow definitions and their schedules (workflows.md section 12; api.md section 13). The daemon's validator decides what a
// definition may be: these are the shapes it answers and takes, nothing is checked here beyond what a form needs to build the body.
import { api } from "../../api";
import type { Decision, Policy } from "../../views/tasks/api";

export type Role = "planner" | "implementer" | "reviewer" | "orchestrator";
export const ROLES: Role[] = ["planner", "implementer", "reviewer", "orchestrator"];

export interface WorkerRef {
  kind: "subagent" | "coder";
  profile: string;
}

/** A step as the daemon writes it (snake_case keys, as in the file). */
export interface Step {
  id: string;
  role: Role;
  worker?: WorkerRef | null;
  model?: string | null;
  gate?: "owner" | null;
  for_each?: "task" | null;
  parallel?: number | null;
  on_changes?: { back_to: string; max_rounds: number; then: "owner" } | null;
  do?: "summary" | "push" | "pull_request" | null;
  /** The remote NAME a `do: push` step pushes to (workflows.md section 30.4); default origin. */
  remote?: string | null;
  output?: string | null;
  isolation?: string | null;
  /** What the workers of this role are checked against in place of the task default (workflows.md section 17.2). */
  budget?: BudgetLimits | null;
  /** The implementer's second worker, for tasks of the class hard (workflows.md section 19.2). */
  hard?: { worker: WorkerRef; model?: string | null } | null;
  /** The paths no worker of a run may change (workflows.md section 31.1), on the implementer step. */
  protect?: string[];
}

/** At most so many requests, tokens and minutes; a unit that is not there is not limited. Set in the file: the form keeps it, it does not edit it. */
export interface BudgetLimits {
  requests?: number;
  tokens?: number;
  minutes?: number;
}

export interface Budget {
  run?: BudgetLimits;
  task?: BudgetLimits;
  stall?: { minutes?: number; requests?: number; repeats?: number };
}

/** A check command the engine runs after each implementer round (workflows.md section 16.2), as the daemon writes it. */
export interface CheckCommand {
  name: string;
  argv: string[];
  cwd?: string | null;
  timeout?: number;
  required?: boolean;
  env?: string[];
}

export interface Definition {
  name: string;
  description: string;
  steps: Step[];
  checks?: CheckCommand[];
  budget?: Budget;
}

/** The owner's approval of one exact command for one project (workflows.md section 16.3). */
export interface CheckApproval {
  id: string;
  project: string;
  name: string;
  argv: string[];
  cwd: string | null;
  timeout: number;
  env: string[];
  files: { path: string; sha256: string }[];
  approvedAt: string;
  /** The command's hash: the key of its network tick (workflows.md section 23.4). */
  hash?: string;
  /** The sandbox terms it was approved under; `legacy`: approved before the sandbox existed (valid as not sandboxed). */
  terms?: { mode: SandboxMode; grants?: string[]; network?: boolean };
  legacy?: boolean;
}

export type SandboxMode = "sandboxed" | "unsandboxed";

/** A project's sandbox policy as it applies now (section 23.4). */
export interface ProjectSandbox {
  project: string;
  mode: SandboxMode;
  grants: string[];
  network: string[];
  /** The workers' commands may reach the network (workflows.md section 29.3). */
  workerNetwork?: boolean;
  /** The coders run in the files-only sandbox (section 29.7). */
  coderSandbox?: boolean;
  setAt: string | null;
  set: boolean;
  legacy: boolean;
}

/** `GET /api/checks/sandbox` (section 23.8). */
export interface SandboxView {
  state: { available: boolean; tool: string; version: string; scope: boolean; reason: string };
  projects: ProjectSandbox[];
  deny: string[];
  home: string;
  limits: { memoryMb: number; tasksMax: number; tmpMb: number };
  protects: string;
  notProtected: string;
}

export interface RunLine {
  at: string;
  status: string;
  result?: string | null;
  runId?: string | null;
  runState?: string | null;
}

/** The schedule of a workflow, or null. */
export interface Schedule {
  id: string;
  enabled: boolean;
  scheduleText: string;
  goal: string;
  project: string;
  nextRun: string | null;
  /** Why it does not run (the definition was deleted or is not valid), else null. */
  problem: string | null;
  runs: RunLine[];
  policy?: Policy;
  /** The last times that did not run. */
  decisions?: Decision[];
}

export interface Row {
  name: string;
  description: string;
  shipped: boolean;
  steps: Step[];
  checks?: CheckCommand[];
  budget?: Budget;
  schedule: Schedule | null;
}

export interface Invalid {
  file: string;
  reason: string;
}

export interface Workers {
  subagent: string[];
  coder: { name: string; mode: "plan" | "edit" }[];
}

export interface Listed {
  workflows: Row[];
  invalid: Invalid[];
  workers: Workers;
}

export interface ScheduleBody {
  schedule: string;
  goal: string;
  project: string;
  enabled?: boolean;
  policy?: Policy;
}

/** One group of the scorecard: the rows of a role, worker, model (and class) summed. Counts only (workflows.md section 18.2). */
export interface ScoreGroup {
  role: "planner" | "implementer" | "reviewer";
  worker: string;
  model: string;
  class: "routine" | "hard" | null;
  tasks: number;
  tooFew: boolean;
  done: number;
  accepted: number;
  failed: number;
  dropped: number;
  stopped: number;
  firstPass: number;
  rounds: number;
  changesReceived: number;
  passesGiven: number;
  checksRun: number;
  checksFailed: number;
  attempts: number;
  retries: number;
  autoRetries: number;
  continuedOtherModel: number;
  limitParks: number;
  budgetParks: number;
  stalls: number;
  requests: number | null;
  requestsRows: number;
  inputTokens: number | null;
  outputTokens: number | null;
  tokensRows: number;
  seconds: number;
  planned: number;
  plannedDone: number;
}

export interface Scorecard {
  minSamples: number;
  rows: number;
  /** Unix seconds of the oldest row. */
  since: number | null;
  dropped: number;
  groups: ScoreGroup[];
  workflows: string[];
}

export interface ScoreQuery {
  workflow?: string;
  days?: number;
  byClass?: boolean;
  /** Also count the replays of backtests (workflows.md section 32.6). */
  backtests?: boolean;
}

const enc = encodeURIComponent;

export const workflowsApi = {
  scorecard: (q: ScoreQuery) => {
    const p = new URLSearchParams();
    if (q.workflow) p.set("workflow", q.workflow);
    if (q.days) p.set("days", String(q.days));
    if (q.byClass) p.set("byClass", "1");
    if (q.backtests) p.set("backtests", "1");
    const qs = p.toString();
    return api.get<Scorecard>(`/api/scorecard${qs ? `?${qs}` : ""}`);
  },
  resetScorecard: () => api.post<{ ok: boolean; removed: number }>("/api/scorecard/reset", { confirm: true }),
  list: () => api.get<Listed>("/api/workflows"),
  create: (definition: Definition) => api.post<{ name: string }>("/api/workflows", { definition }),
  replace: (name: string, definition: Definition) => api.put<{ name: string }>(`/api/workflows/${enc(name)}`, { definition }),
  duplicate: (name: string, copy?: string) => api.post<{ name: string }>(`/api/workflows/${enc(name)}/duplicate`, copy ? { name: copy } : {}),
  remove: (name: string) => api.del<unknown>(`/api/workflows/${enc(name)}`),
  putSchedule: (name: string, body: ScheduleBody) => api.put<{ schedule: Schedule }>(`/api/workflows/${enc(name)}/schedule`, body),
  removeSchedule: (name: string) => api.del<unknown>(`/api/workflows/${enc(name)}/schedule`),
  approvals: () => api.get<{ approvals: CheckApproval[] }>("/api/checks/approvals"),
  revokeApproval: (id: string) => api.del<unknown>(`/api/checks/approvals/${enc(id)}`),
  sandbox: () => api.get<SandboxView>("/api/checks/sandbox"),
  setSandbox: (body: { project: string; mode: SandboxMode; grants: string[]; network: string[]; workerNetwork?: boolean; coderSandbox?: boolean }) => api.put<ProjectSandbox>("/api/checks/sandbox", body),
};

export const NAME_RULE = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** What each role does, for the form and the detail. */
export const ROLE_ABOUT: Record<Role, string> = {
  planner: "Reads the project and splits the job into tasks.",
  implementer: "Does one task at a time and reports.",
  reviewer: "Reads each task's change and passes it or sends findings back.",
  orchestrator: "Writes the run's report.",
};

export const hasWorker = (role: Role) => role !== "orchestrator";

/** A new step of a role, with the fields that role needs. `earlier` are the steps before it. */
export function newStep(role: Role, existing: Step[]): Step {
  const taken = new Set(existing.map((s) => s.id));
  let id: string = role;
  for (let n = 2; taken.has(id); n++) id = `${role}-${n}`;
  switch (role) {
    case "planner":
      return { id, role, worker: { kind: "subagent", profile: "planner" }, gate: "owner" };
    case "implementer":
      return { id, role, worker: { kind: "subagent", profile: "implementer" }, for_each: "task", parallel: 1 };
    case "reviewer": {
      const back = existing.find((s) => s.role === "implementer");
      return { id, role, worker: { kind: "subagent", profile: "reviewer" }, for_each: "task", on_changes: back ? { back_to: back.id, max_rounds: 3, then: "owner" } : null };
    }
    default:
      return { id, role, do: "summary" };
  }
}

const ORDER: Record<Role, number> = { planner: 0, implementer: 1, reviewer: 2, orchestrator: 3 };

/** The roles a new step may take: the ones the definition has not used yet. */
export function freeRoles(steps: Step[]): Role[] {
  return ROLES.filter((r) => !steps.some((s) => s.role === r));
}

/** Where a new step of `role` goes: the engine wants planner, implementer, reviewer, orchestrator. */
export function insertAt(steps: Step[], role: Role): number {
  const i = steps.findIndex((s) => ORDER[s.role] > ORDER[role]);
  return i < 0 ? steps.length : i;
}

/** The ids of a definition's steps may be renamed: the reviewer's `back_to` follows. */
export function renamed(steps: Step[], i: number, next: Step): Step[] {
  const before = steps[i].id;
  return steps.map((s, j) => (j === i ? next : s.on_changes?.back_to === before && next.id !== before ? { ...s, on_changes: { ...s.on_changes, back_to: next.id } } : s));
}

/** A check number in a daemon sentence (`checks[1].argv...`), -1 for the list (`checks: at most 8`), null when it is not about checks. */
export function checkOfError(message: string): number | null {
  const m = /^checks(?:\[(\d+)\])?/.exec(message);
  return m ? (m[1] === undefined ? -1 : Number(m[1])) : null;
}

/** A step number in a daemon sentence (`steps[2].on_changes...`), or -1 when it names none. */
export function stepOfError(message: string): number {
  const m = /^steps\[(\d+)\]/.exec(message);
  return m ? Number(m[1]) : -1;
}
