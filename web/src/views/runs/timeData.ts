// A run's time as a waterfall (docs/specs/diagrams.md section 10.2): a pure function of the run and the moment, no React. It reads
// `attempts`, which the engine closes on every end; worker records of a resumed session keep an old end. Bad times never throw.
import type { Span, SpanStatus, Waterfall } from "../../components/diagram/data";
import { cutLabel } from "./graphData";
import { taskWord } from "./model";
import type { Attempt, Task, TaskState } from "./apiTypes";
import type { Run } from "./apiTypesRun";

export const MAX_SPANS = 200;
/** A start this far ahead of the page's clock is a clock that differs, not a broken time. */
const SKEW = 60_000;

export interface RunTime {
  d: Waterfall;
  /** A span is open: now moves. */
  open: boolean;
  /** Set when not every span is shown. */
  note: string;
}

export const runOver = (state: Run["state"]): boolean => state === "done" || state === "failed" || state === "stopped";

const TASK_END: Partial<Record<TaskState, SpanStatus>> = { failed: "error", dropped: "cancelled", stopped: "cancelled" };
const outcomeStatus = (outcome: string | null): SpanStatus => (outcome === "done" || outcome === "accepted" ? "ok" : outcome === "failed" ? "error" : "cancelled");

/** In ms; `null`: not a time. */
function read(iso: string | null | undefined): number | null {
  const at = typeof iso === "string" ? Date.parse(iso) : NaN;
  return Number.isFinite(at) && at >= 0 ? at : null;
}

/** A start, or `null` when it is unreadable or too far in the future. */
function startOf(iso: string | null | undefined, now: number): number | null {
  const at = read(iso);
  return at === null || at > now + SKEW ? null : Math.min(at, now);
}

interface Found { name: string; start: number; end: number | null; status: SpanStatus }

/** The span from `start`: `ended` is its recorded end (none: still open), `status` what an ended one says. */
function spanOf(name: string, start: number, ended: string | null | undefined, status: SpanStatus, over: boolean, now: number, cut: number): Found | null {
  if (ended === null || ended === undefined || ended === "") {
    return over ? { name, start, end: Math.max(start, cut), status: "cancelled" } : { name, start, end: null, status: "running" };
  }
  const end = read(ended);
  return end === null ? null : { name, start, end: Math.max(start, Math.min(end, now)), status };
}

/** It stands under its task, so the task is not said again; of `subagent:implementer` the part that tells. */
function attemptName(a: Attempt): string {
  const how = a.outcome ? `: ${a.outcome}` : "";
  return cutLabel(`attempt ${a.n}${how}, ${a.worker.replace(/^subagent:/, "")}`);
}

function taskSpans(task: Task, over: boolean, now: number, cut: number): { root: Found; children: Found[] } | null {
  const children: Found[] = [];
  for (const a of task.attempts ?? []) {
    const start = startOf(a.startedAt, now);
    if (start === null) continue;
    const child = spanOf(attemptName(a), start, a.endedAt, outcomeStatus(a.outcome), over, now, cut);
    if (child) children.push(child);
  }
  const start = startOf(task.startedAt, now) ?? (children.length ? Math.min(...children.map((c) => c.start)) : null);
  if (start === null) return null;
  const ended = task.state === "done" || TASK_END[task.state] !== undefined;
  const waits = !over && (task.state === "parked" || task.state === "needs_owner") ? ` (${taskWord(task.state)})` : "";
  const name = `${cutLabel(`${task.id} ${task.title}`.trim(), 60 - waits.length)}${waits}`;
  // A task that ended without a recorded end ends with its last attempt.
  const last = children.reduce<number | null>((m, c) => (c.end === null ? m : Math.max(m ?? c.end, c.end)), null);
  const recorded = task.endedAt ?? (ended && last !== null ? new Date(last).toISOString() : null);
  const root = spanOf(name, start, recorded, TASK_END[task.state] ?? "ok", over, now, cut);
  return root ? { root, children } : null;
}

/** The waterfall of the run, or `null` when no task has a time to show. */
export function runTime(run: Run, now: number): RunTime | null {
  const over = runOver(run.state);
  const updated = read(run.updatedAt);
  const cut = updated === null ? 0 : Math.min(updated, now);
  const tasks = run.tasks.map((t) => taskSpans(t, over, now, cut)).filter((t) => t !== null);
  if (!tasks.length) return null;
  const full = tasks.reduce((n, t) => n + 1 + t.children.length, 0) <= MAX_SPANS;
  const shown = full ? tasks : tasks.slice(0, MAX_SPANS).map((t) => ({ root: t.root, children: [] }));
  const zero = Math.min(...shown.flatMap((t) => [t.root.start, ...t.children.map((c) => c.start)]));
  const seconds = (at: number) => Math.max(0, (at - zero) / 1000);
  const span = (id: string, f: Found, parent?: string): Span => ({
    id, name: f.name, start: seconds(f.start), ...(f.end === null ? {} : { end: seconds(f.end) }), ...(parent ? { parent } : {}), status: f.status,
  });
  const spans = shown.flatMap((t, i) => [span(`t${i}`, t.root), ...t.children.map((c, j) => span(`t${i}a${j}`, c, `t${i}`))]);
  const open = spans.some((s) => s.status === "running");
  const note = full ? "" : tasks.length > MAX_SPANS ? `Too many to draw: the first ${MAX_SPANS} tasks, without their attempts.` : "Too many to draw with their attempts: the tasks only.";
  return { d: { title: "Time", evidence: "measured", type: "waterfall", unit: "s", spans, clock: true, ...(open ? { now: seconds(now) } : {}) }, open, note };
}
