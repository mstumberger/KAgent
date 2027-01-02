// The runs routes: the types of what they carry (workflows.md section 6, api.md section 13), moved from api.ts.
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
  /** The conversation the run was started from (flows.md section 1.5), or null. */
  originSession?: string | null;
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
  /** The write-set refused the call or the round; `protect`, `protect_diff`: a protected path did (workflows.md section 31). */
  how: "tool" | "diff" | "protect" | "protect_diff";
  round?: number;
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
