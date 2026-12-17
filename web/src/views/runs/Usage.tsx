// What a run, a task and its attempts used (workflows.md sections 14 and 15). Numbers are the daemon's, `null` is "not reported";
// everything a worker or a tool wrote (a reason) is shown as text, never as HTML (React escapes it).
import type { Attempt, Task, Totals } from "./api";
import { noUsage, usageLine, when } from "./model";

export function UsageLine({ usage, label, kind }: { usage: Totals | undefined | null; label?: string; kind: string }) {
  if (noUsage(usage)) return null;
  return (
    <p className="rn-usage" data-usage={kind}>
      {label ? <strong>{label}: </strong> : null}
      {usageLine(usage as Totals)}
    </p>
  );
}

const OUTCOME: Record<string, string> = { done: "done", accepted: "accepted by you", failed: "failed", dropped: "dropped", stopped: "stopped", budget: "stopped at its budget, continued with another model", paused: "cut off by Pause", restarted: "cut off by a restart" };

function Row({ a }: { a: Attempt }) {
  return (
    <li data-attempt={a.n} data-outcome={a.outcome ?? "open"}>
      <div>
        <strong>Attempt {a.n}</strong>
        {a.auto ? " (started by itself after a transient failure)" : ""}: {a.outcome ? OUTCOME[a.outcome] ?? a.outcome : "running"}
        {a.transient ? " (transient)" : ""}
        <span className="rn-none"> {a.worker}{a.model ? `, ${a.model}` : ""}, {when(a.startedAt)}</span>
      </div>
      {a.reason && <div className="rn-none rn-attempt-reason">{a.reason}</div>}
      {!noUsage(a.usage) && <div className="rn-none">{usageLine(a.usage)}</div>}
    </li>
  );
}

/** The attempts of a task, collapsed: the summary says how many and how the last one ended. */
export function Attempts({ task }: { task: Task }) {
  const list = task.attempts ?? [];
  if (list.length === 0) return null;
  const last = list[list.length - 1];
  return (
    <details className="rn-attempts" data-task={task.id}>
      <summary>
        {list.length} attempt{list.length === 1 ? "" : "s"}
        {last.outcome ? `, the last ${OUTCOME[last.outcome] ?? last.outcome}` : ", one running"}
      </summary>
      <ol>
        {list.map((a) => (
          <Row key={a.n} a={a} />
        ))}
      </ol>
    </details>
  );
}
