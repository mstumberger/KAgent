// The class of a task and the worker it gets (workflows.md section 19): a chip, the worker, what could not be read, and at the plan gate the
// owner's choice per task. Everything the planner wrote (the note) is shown as text.
import type { Run, Task, TaskClass } from "./api";

/** `subagent:general (p::strong)` as words. */
export function workerWord(t: Task): string {
  const a = t.assigned;
  if (!a) return "";
  return `${a.worker.replace(":", " ")}${a.model ? `, ${a.model}` : ""}`;
}

/** The class chip, and the worker it picked when the definition has two. */
export function ClassCell({ run, task }: { run: Run; task: Task }) {
  const hard = task.class === "hard";
  const a = task.assigned;
  if (!run.hasClasses && !hard && !task.classNote) return null;
  return (
    <div className="rn-class" data-class-of={task.id}>
      <span className="rn-chip" data-class={task.class ?? "routine"}>{task.class ?? "routine"}</span>
      {run.hasClasses && a && (
        <span className="rn-class-worker" data-assigned={task.id}> {workerWord(task)}{task.classBy === "owner" ? ", set by you" : ""}</span>
      )}
      {!run.hasClasses && hard && <span className="rn-none"> not used: this workflow has one implementer worker</span>}
      {task.classNote && <div className="rn-none rn-class-note" data-class-note={task.id}>{task.classNote}</div>}
    </div>
  );
}

/** The owner's choice of a class, before he approves: two radio-like buttons with the worker each one gets. */
export function ClassPicker({ run, task, value, onChange }: { run: Run; task: Task; value: TaskClass; onChange: (c: TaskClass) => void }) {
  const step = run.definition.steps.find((s) => s.role === "implementer");
  const worker = (c: TaskClass) => {
    const w = c === "hard" ? step?.hard?.worker : step?.worker;
    const m = c === "hard" ? step?.hard?.model : step?.model;
    return w ? `${w.kind} ${w.profile}${m ? `, ${m}` : ""}` : "";
  };
  return (
    <span className="rn-classpick" role="radiogroup" aria-label={`Class of ${task.id}`}>
      {(["routine", "hard"] as const).map((c) => (
        <button key={c} type="button" role="radio" aria-checked={value === c} data-class-choice={c} title={worker(c)} onClick={() => onChange(c)}>
          {c}
        </button>
      ))}
      <span className="rn-none rn-class-worker" data-assigned-now={task.id}>{worker(value)}</span>
    </span>
  );
}
