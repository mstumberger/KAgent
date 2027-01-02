// The runs routes: the types of a run, its steps, the pins and the forms (workflows.md section 6), moved from api.ts.
import type { EventRecord } from "../../settings/workflows/triggersApi";
import type { RunRow, PendingCheck, Totals, Limits, BudgetView, StackEntry, Conflicts, TaskClass, Task, MemberView, RunJoined, Question, Message } from "./apiTypes";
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
  /** Set on a replay of a backtest (workflows.md section 32.3). */
  backtest?: { id: string; source: string } | null;
  /** What the run ran with; null for a run of before they were recorded. */
  pins?: Pins | null;
  /** The paths no worker of the run may change (workflows.md section 31); only added to. */
  /** The trigger that started the run, and the event it is about (triggers.md): a stranger's text, shown as text. */
  trigger?: { id: string; key: string; depth: number };
  event?: EventRecord;
  protected?: { pattern: string; by: "definition" | "owner"; at: string }[];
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

/** `POST /api/runs/:id/export`: the archive that was written. */
export interface Exported {
  path: string;
  files: number;
  bytes: number;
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
  /** The conversation the run is started from (flows.md section 1). */
  session?: string;
}
