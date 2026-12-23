// The ladder of a task (workflows.md sections 27.7 and 27.9): edited, checked, committed, joined, pushed, merged by the owner, each recorded,
// missing or not reached, from the daemon's records only. A worker's report never moves a rung; a waiting worker is not finished.
import type { Ladder, Rung, Task } from "./api";

const RUNGS: { rung: Rung; label: string }[] = [
  { rung: "edited", label: "edited" },
  { rung: "checked", label: "checked" },
  { rung: "committed", label: "committed" },
  { rung: "joined", label: "joined" },
  { rung: "pushed", label: "pushed" },
  { rung: "merged_by_owner", label: "merged by you" },
];

/** Whether a rung has its record: each is its own fact, so a task can be committed and not checked. */
function recorded(l: Ladder, r: Rung): boolean {
  switch (r) {
    case "edited": return l.editedCount > 0 || !!l.commit;
    case "checked": return l.checks.length > 0;
    case "committed": return !!l.commit;
    case "joined": return !!l.joined;
    case "pushed": return !!l.pushed;
    default: return false;
  }
}

function detail(l: Ladder, r: Rung): string {
  switch (r) {
    case "edited": return l.editedCount > 0 ? `${l.editedCount} ${l.editedCount === 1 ? "file" : "files"}` : "";
    case "checked": return l.checks.length === 0 ? "tests not run" : l.checks.map((c) => `${c.name} ${c.passed ? "passed" : "failed"}${c.counts ? ` (${c.counts})` : ""}${c.by === "worker" ? ", the worker's" : ""}`).join("; ");
    case "committed": return l.commit ? l.commit.slice(0, 7) : "";
    case "joined": return l.joined ? l.joined.slice(0, 7) : "";
    case "pushed": return l.pushed ? l.pushed : l.pushNote ? l.pushNote : "not pushed";
    default: return "";
  }
}

/** Shown for a task that started or has a record. */
export function hasLadder(t: Task): boolean {
  const l = t.ladder;
  return !!l && (l.rung !== "none" || l.waiting || l.checks.length > 0 || !["waiting", "blocked"].includes(t.state));
}

export function TaskLadder({ task }: { task: Task }) {
  const l = task.ladder;
  if (!l || !hasLadder(task)) return null;
  const top = RUNGS.findIndex((x) => x.rung === l.rung);
  return (
    <div className="rn-ladder" data-ladder={task.id} data-rung={l.rung} aria-label={`What ${task.id} reached`}>
      {l.waiting && <div className="rn-ladder-waiting" data-waiting={task.id}>Waiting for its worker's return: not finished.</div>}
      <ol className="rn-rungs">
        {RUNGS.map((x, i) => {
          const has = recorded(l, x.rung);
          const state = has ? "recorded" : i <= top ? "missing" : "not reached";
          const d = detail(l, x.rung);
          return (
            <li key={x.rung} data-rung-item={x.rung} data-state={state} data-failed={x.rung === "checked" && l.checks.some((c) => !c.passed) ? "yes" : undefined}>
              <span className="rn-rung-name">{x.label}</span>
              <span className="rn-rung-state">{state}</span>
              {d && (has || x.rung === "checked" || x.rung === "pushed") ? <span className="rn-rung-detail">{d}</span> : null}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
