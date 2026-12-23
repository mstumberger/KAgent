// The runs routes (workflows.md section 6, api.md section 13): the types and the client.
import { api, ApiError } from "../../api";
import type { Diff } from "../../components/diff/model";

export type RunState = "planning" | "awaiting_approval" | "awaiting_checks" | "working" | "paused" | "parked" | "done" | "stopped" | "failed";
export type TaskState = "waiting" | "blocked" | "implementing" | "in_review" | "changes" | "parked" | "joining" | "needs_owner" | "done" | "dropped" | "failed" | "stopped";
export type Choice = "more_round" | "accept" | "drop";

/** A row of `GET /api/runs`. */
export interface RunRow {
  id: string;
  title: string;
  workflow: string;
  project: string;
  state: RunState;
  reason: string;
  done: number;
  total: number;
  needsOwner: boolean;
  /** A task waits at a budget or a stall for the owner. */
  waiting?: boolean;
  ticket: string | null;
  /** Set on a candidate of a comparison (workflows.md section 22): the Compare page shows those, the tree does not. */
  comparison?: { id: string; label: string } | null;
  createdAt: string;
  updatedAt: string;
}

/** The implementer's answer to one finding (workflows.md section 27.2). `why` is a worker's words: text only. */
export interface FindingAnswer {
  kind: "fixed" | "partly" | "declined";
  why: string;
  round: number;
}

export interface Finding {
  severity: "must" | "should";
  file: string;
  line: number;
  what: string;
  why: string;
  /** The engine's id in the task (`f1`, ...); absent in a run written before OH-4 (section 27.1). */
  id?: string;
  by?: "reviewer" | "engine";
  answer?: FindingAnswer | null;
  earlier?: FindingAnswer[];
  repeats?: string | null;
  evidence?: { check?: string; call?: string } | null;
  /** Why it did not go back: a repeat of a declined finding without evidence the engine verified (section 27.4). */
  held?: string | null;
  reopened?: { at: string; by: "owner" | "evidence" } | null;
}

/** The reviewer's three axes (section 27.3). */
export interface Axis {
  level: "low" | "medium" | "high";
  why: string;
}
export interface Axes {
  risk: Axis;
  impact: Axis;
  attention: Axis;
}

export type CheckOutcome = "passed" | "failed" | "timed_out" | "signalled" | "cancelled" | "refused" | "not_approved" | "no_sandbox" | "no_gate" | "error";

/** The sandbox terms a check runs under (workflows.md section 23.5): for `unsandboxed` only the mode. */
export interface CheckTerms {
  mode: "sandboxed" | "unsandboxed";
  grants?: string[];
  network?: boolean;
}

/** How a check ran in the sandbox (section 23.7); null: unsandboxed, as the owner. */
export interface SandboxFacts {
  tool: string;
  network: boolean;
  grants: string[];
}

/** A check KAgent ran itself after a round (workflows.md section 16.5). `head` and `tail` were printed by the project's code: text only. */
export interface CheckResult {
  name: string;
  argv: string[];
  cwd: string | null;
  required: boolean;
  outcome: CheckOutcome;
  exitCode: number | null;
  signal: number | null;
  seconds: number;
  commit: string | null;
  dirty: boolean;
  head: string;
  tail: string;
  bytes: number;
  truncated: boolean;
  scriptsChanged: string[];
  reason: string;
  /** The gate's own line per step (workflows.md section 16.9); empty for every other check. */
  lines?: string[];
  sandbox?: SandboxFacts | null;
}

/** A check command that waits for the owner's approval for the run's project (workflows.md section 16.3). */
export interface PendingCheck {
  name: string;
  argv: string[];
  cwd: string | null;
  timeout: number;
  env: string[];
  required: boolean;
  hash: string;
  files: string[];
  terms?: CheckTerms;
}

export interface Round {
  round: number;
  report: string;
  verdict: "pass" | "changes" | null;
  findings: Finding[];
  checks?: CheckResult[];
  axes?: Axes | null;
  answersMissing?: string[];
}

export interface ProgressStep {
  title: string;
  status: "pending" | "in_progress" | "completed";
}

/** What workers used (workflows.md section 14): `null` is "not reported", never 0. */
export interface Totals {
  requests: number | null;
  inputTokens: number | null;
  outputTokens: number | null;
  cost: number | null;
  seconds: number;
  unreportedRequests: number;
  unpricedRequests: number;
  refused: number;
}

export interface WorkerRecord {
  role: string;
  session: string;
  round: number;
  startedAt: string;
  endedAt: string | null;
  usage?: Totals;
  attempt?: number;
  model?: string | null;
  /** KAgent's own line of the files this worker replaced that were there before it (agents.md section 2b): text only. */
  replaced?: string | null;
}

/** One try at a task (workflows.md section 15.1). `reason` is words of the engine, a worker or a tool: text only. */
export interface Attempt {
  n: number;
  startedAt: string;
  endedAt: string | null;
  worker: string;
  model: string | null;
  auto: boolean;
  outcome: string | null;
  transient: boolean;
  reason: string;
  usage: Totals;
  checks?: { round: number; name: string; outcome: CheckOutcome }[];
}

/** Why a task waits for the owner at a budget or a stall (workflows.md section 17.5): numbers in the unit (minutes whole). */
export interface Hold {
  kind: "budget" | "stall";
  scope: "task" | "run";
  unit: "requests" | "tokens" | "minutes" | "repeats";
  used: number;
  limit: number;
  over: number;
}

/** Why a task waits for a usage limit to reset (workflows.md section 13.2), or for the owner (`hold`). */
export interface Park {
  reason: string;
  until: string | null;
  since: string;
  stage: TaskState;
  auto: boolean;
  hold?: Hold | null;
}

/** At most so many requests, tokens and minutes; a unit that is not there is not limited (workflows.md section 17). */
export interface Limits {
  requests?: number;
  tokens?: number;
  minutes?: number;
}

export interface BudgetRow {
  limits: Limits;
  used: { requests: number; tokens: number; seconds: number };
  /** The threshold (70 or 90) announced for a unit at its limit now (workflows.md section 17.12). */
  warned?: { requests?: number; tokens?: number; minutes?: number };
}

/** What the engine enforces and what is used, computed by the daemon (workflows.md section 17.8). `null`: nothing is limited. */
export interface BudgetView {
  run: BudgetRow;
  tasks: Record<string, BudgetRow>;
  stall: { minutes?: number; requests?: number; repeats?: number } | null;
}

/** The task's own git worktree and branch (workflows.md section 13.6). */
export interface TaskTree {
  n: number;
  path: string;
  branch: string;
  baseBranch: string;
  baseSha: string;
  baseKind: "project" | "task";
  alsoDepends: string[];
}

/** One branch of the run's stack (workflows.md section 13.9). Text from a worker: shown as text only. */
export interface StackEntry {
  order: number;
  task: string;
  title: string;
  state: string;
  branch: string;
  baseBranch: string;
  baseSha: string;
  baseKind: string;
  commits: { sha: string; subject: string }[];
  commitCount: number;
  worktree: string;
  worktreeState: "present" | "removed";
  verified: string;
  notVerified: string;
  alsoDepends: string[];
  /** The checks KAgent ran itself on the task's last round with checks. */
  engineChecks?: { run: number; passed: number; failed: number; commit: string; lines: { name: string; required: boolean; outcome: CheckOutcome; ran?: string }[] } | null;
}

/** One pair of the merge check (workflows.md section 20): facts, nothing was merged. `files` are escaped paths from the repository: text only. */
export interface ConflictPair {
  a: string;
  b: string;
  bKind: "task" | "project";
  aSha: string;
  bSha: string;
  outcome: "clean" | "conflicts" | "notChecked";
  files: string[];
  fileCount: number;
  why: string;
}

export interface Conflicts {
  pairs: ConflictPair[];
  note: string;
  checkedAt: string | null;
}

export type TaskClass = "routine" | "hard";

/** The worker a task gets (`kind:profile`) and whether its class picked it (the definition has two workers). */
export interface Assigned {
  worker: string;
  model: string | null;
  byClass: boolean;
}

export type Rung = "none" | "edited" | "checked" | "committed" | "joined" | "pushed" | "merged_by_owner";

/** One command whose exit is known: a check KAgent ran, or a test command of the worker. `name` of a worker's command is its words. */
export interface CheckFact {
  name: string;
  by: "kagent" | "worker";
  passed: boolean;
  exit?: number | null;
  counts?: string | null;
  round: number;
}

export interface Ladder {
  rung: Rung;
  edited: string[];
  editedCount: number;
  checks: CheckFact[];
  commit?: string | null;
  joined?: string | null;
  pushed?: string | null;
  pushNote?: string | null;
  waiting: boolean;
}

export interface Task {
  id: string;
  title: string;
  description: string;
  doneWhen: string[];
  dependsOn: string[];
  files: string[];
  ticket: string | null;
  kaTicket: string | null;
  state: TaskState;
  round: number;
  extraRounds: number;
  accepted: boolean;
  error: string;
  rounds: Round[];
  workers: WorkerRecord[];
  progress: ProgressStep[];
  changedFiles: string[];
  park?: Park | null;
  parks?: number;
  worktree?: TaskTree | null;
  usage?: Totals;
  attempts?: Attempt[];
  autoRetries?: number;
  /** The model the owner picked for a role of this task, by role word (workflows.md section 17.6). */
  models?: Record<string, string>;
  /** `routine` or `hard` (workflows.md section 19). Only the planner at the gate and the owner before he approves set it. */
  class?: TaskClass;
  /** Why the planner's value could not be read (the class is routine). Text. */
  classNote?: string | null;
  classBy?: "planner" | "owner";
  classFixed?: boolean;
  /** What the task will get, computed by the daemon from the definition. */
  assigned?: Assigned | null;
  /** What the task reached, from the engine's records (workflows.md section 27.7); computed by the daemon. */
  ladder?: Ladder | null;
  /** The paths the task may change, relative to its folder (workflows.md section 25.6); absent: not limited. */
  mayChange?: string[] | null;
  /** What its worker may do: edit, test, commit (absent with a write-set: edit and test). */
  actions?: string[] | null;
  /** Writes that were refused, by a tool or on the round's diff. */
  writeRefusals?: WriteRefusal[];
  /** The member of a team and its history (workflows.md section 26): absent without a team. */
  team?: TaskTeam | null;
  startedAt: string | null;
  endedAt: string | null;
}

export interface TaskTeam {
  assignee: string;
  by?: "planner" | "owner";
  reassigned?: { from: string; to: string; at: string; state: string }[];
  reviews?: { round: number; member: string }[];
  join?: { how: "already" | "fast-forward" | "merge"; commit: string; taskTip: string; at: string } | null;
  joinConflicts?: number;
}

/** A member at the gate: who it is, what it is for the rule "never the same tool", and whether it can run now. */
export interface MemberView {
  name: string;
  worker: string;
  model: string | null;
  tool: string;
  goodFor: string;
  limit: number;
  ready: boolean;
  why: string;
}

export interface RunJoined {
  branch: string;
  base: string;
  tip: string;
  tasks: { task: string; n: number; how: string; commit: string; at: string }[];
}

export interface WriteRefusal {
  at: string;
  how: "tool" | "diff";
  tool: string;
  path: string;
  why: string;
}

export interface Question {
  id: string;
  task: string;
  text: string;
  options: string[];
  blocking: boolean;
  state: "open" | "escalated" | "answered";
  askedAt: string;
  answer: string | null;
  answeredBy: string | null;
}

export interface Message {
  id: string;
  task: string;
  text: string;
  state: "queued" | "delivered" | "expired";
  at: string;
  deliveredAt: string | null;
  /** The owner's exact words the orchestrator relayed with the message (workflows.md section 25.5). */
  ownerText?: string | null;
}

export interface Step {
  id: string;
  role: "planner" | "implementer" | "reviewer" | "orchestrator";
  worker: { kind: string; profile: string } | null;
  model: string | null;
  gate: string | null;
  /** The implementer step's second worker, for hard tasks (workflows.md section 19.2). */
  hard?: { worker: { kind: string; profile: string }; model?: string | null } | null;
}

/** `GET /api/runs/:id`. */
export interface Run extends Omit<RunRow, "done" | "total" | "needsOwner"> {
  goal: string;
  definition: { name: string; description: string; steps: Step[]; checks?: { name: string; argv: string[] }[] };
  originSession: string | null;
  runSession: string;
  planSummary: string;
  tasks: Task[];
  questions: Question[];
  messages: Message[];
  plannerSession: string | null;
  rejections: number;
  report: string;
  parkedUntil?: string | null;
  base?: { branch: string; sha: string; dirty: boolean } | null;
  stack?: StackEntry[];
  /** The push step's cards (workflows.md section 30.8). */
  pushes?: import("./pushApi").PushEntry[];
  /** Which task branches would not merge cleanly (workflows.md section 20). */
  conflicts?: Conflicts | null;
  usage?: Totals;
  plannerUsage?: Totals;
  pendingChecks?: PendingCheck[];
  /** The limits that apply and what is used (workflows.md section 17.8); the owner's raises are stored on the run. */
  budget?: BudgetView | null;
  /** The implementer step has a second worker for hard tasks (workflows.md section 19.2). */
  hasClasses?: boolean;
  /** The project's provider rule and the workers it refuses (workflows.md section 21); null without a rule that restricts. */
  providerRule?: ProviderRule | null;
  /** What the run ran with; null for a run of before they were recorded. */
  pins?: Pins | null;
  /** What the workers' commands run in (workflows.md section 29.8); `missing`: a command was refused, no sandbox here. */
  workerSandbox?: { mode: "sandboxed" | "unsandboxed"; network?: boolean; coders?: boolean; legacy?: boolean; missing?: string | null } | null;
  /** The same in the page's words, from the daemon. */
  workerSandboxWords?: string;
  rerun?: RerunView;
  /** The team at the gate: the members and what holds the approval (workflows.md section 26.3); null without a team. */
  teamView?: { members: MemberView[]; problems: string[] } | null;
  /** The run's branch of a team and the tasks joined into it, in order (section 26.5). */
  joined?: RunJoined | null;
  raised?: { run?: Limits; tasks?: Record<string, Limits> };
  /** Limits an answer or a stream went past: the overshoot is said, never hidden. */
  over?: { task: string; scope: "task" | "run"; unit: "requests" | "tokens" | "minutes"; used: number; limit: number }[];
}

/** What a run ran with (workflows.md section 28), without the recorded prompts. */
export interface Pins {
  version: number;
  engine: string;
  definitionHash: string;
  definitionShort: string;
  checksHash: string;
  checksShort: string;
  checks: number;
  profiles: { kind: string; name: string; hash: string; short: string; model: string; recorded: boolean; withheld?: string | null; promptChars?: number | null }[];
  models: { who: string; model: string }[];
  rerunOf?: string | null;
}

/** Whether the run can be started again from its pins now, else why not. */
export interface RerunView {
  ok: boolean;
  pinned: boolean;
  why?: string;
}

/** `GET /api/runs/:id/pins`: the recorded profiles with their prompts (opened by the owner only). */
export interface PinsFull {
  pins: { profiles: { kind: string; name: string; subagent?: { prompt: string; model: string; description: string } | null; coder?: { tool: string; mode: string; model: string } | null; withheld?: string | null }[] };
}

export interface ProviderRule {
  text: string;
  refused: { task: string; role: string; worker: string; why: string }[];
}

export interface WorkflowInfo {
  name: string;
  description: string;
  shipped: boolean;
  steps: Step[];
}

export interface TaskEdit {
  id: string;
  title?: string;
  /** The owner's class for the task: exactly routine or hard. */
  class?: TaskClass;
  /** The owner's member of the team for the task: exactly a name of the roster. */
  assignee?: string;
}

export interface NewRun {
  workflow: string;
  project: string;
  goal: string;
  ticket?: string;
  models?: Record<string, string>;
}

const enc = encodeURIComponent;

export const runsApi = {
  workflows: () => api.get<{ workflows: WorkflowInfo[]; invalid: { file: string; reason: string }[] }>("/api/workflows"),
  list: () => api.get<{ runs: RunRow[] }>("/api/runs"),
  get: (id: string) => api.get<Run>(`/api/runs/${enc(id)}`),
  start: (body: NewRun) => api.post<Run>("/api/runs", body),
  /** Re-run with the same pins (workflows.md section 28): a new run from the recorded versions. */
  rerun: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/rerun`, {}),
  pins: (id: string) => api.get<PinsFull>(`/api/runs/${enc(id)}/pins`),
  stop: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/stop`, {}),
  pause: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/pause`, {}),
  resume: (id: string) => api.post<Run>(`/api/runs/${enc(id)}/continue`, {}),
  approve: (id: string, tasks?: TaskEdit[]) => api.post<Run>(`/api/runs/${enc(id)}/plan`, { action: "approve", ...(tasks ? { tasks } : {}) }),
  reject: (id: string, reason: string) => api.post<Run>(`/api/runs/${enc(id)}/plan`, { action: "reject", reason }),
  /** Reassign (workflows.md section 26.6): the owner gives a task of a team to another member. */
  assign: (id: string, task: string, member: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/assign`, { member }),
  retry: (id: string, task: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/retry`, {}),
  reopen: (id: string, task: string, finding: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/findings/${enc(finding)}/reopen`, {}),
  continueTask: (id: string, task: string) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/continue`, {}),
  cleanup: (id: string) => api.post<{ removed: { task: string; path: string }[]; kept: { task: string; path: string; why: string }[] }>(`/api/runs/${enc(id)}/worktrees/cleanup`, {}),
  approveChecks: (id: string, hashes: string[]) => api.post<Run>(`/api/runs/${enc(id)}/checks/approve`, { hashes }),
  /** Raise (workflows.md section 17.6): the new limits, for the task or the whole run. */
  raise: (id: string, task: string, body: { scope: "task" | "run" } & Limits) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/budget`, body),
  /** Continue with another model: a new attempt that uses it (and the raise it needs, for a task at its budget). */
  switchModel: (id: string, task: string, body: { model: string } & Limits) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/model`, body),
  decide: (id: string, task: string, choice: Choice) => api.post<Run>(`/api/runs/${enc(id)}/tasks/${enc(task)}/decision`, { choice }),
  /** The owner's line comments on a task's diff, as one note to its worker (diff.md section 9). */
  comment: (id: string, task: string, comments: { path: string; line: number; side: "new" | "old"; text: string }[]) => api.post<{ via: "steering" | "mailbox"; id: string; state: string; comments: number }>(`/api/runs/${enc(id)}/tasks/${enc(task)}/comments`, { comments }),
  answer: (id: string, qid: string, text: string) => api.post<Run>(`/api/runs/${enc(id)}/questions/${enc(qid)}/answer`, { text }),
  diff: (id: string, task: string) => api.get<{ project: string; from: string; files: string[]; diff: Diff }>(`/api/runs/${enc(id)}/tasks/${enc(task)}/diff`),
};

export function errorMessage(e: unknown): string {
  return e instanceof ApiError ? e.message : e instanceof Error ? e.message : String(e);
}
