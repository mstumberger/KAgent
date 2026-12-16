// The team of a run (workflows.md section 26): who does what at the plan gate (the members, what cannot run, the owner's assignee),
// who wrote and reviewed each task, the owner's Reassign, and the run's joined branch. Every name and reason is text.
import { useState } from "react";
import Select from "../../settings/Select";
import { errorMessage, runsApi, type Run, type Task } from "./api";
import Select from "../../settings/Select";

/** Writer, then the reviewer of the last round: `codex -> claude`. */
export function whoLine(task: Task): string {
  const team = task.team;
  if (!team) return "";
  const reviewer = team.reviews && team.reviews.length > 0 ? team.reviews[team.reviews.length - 1].member : "";
  return reviewer ? `${team.assignee} -> ${reviewer}` : team.assignee;
}

/** The members at the gate, the problems that hold the approval, and a selector per task. */
export function TeamGate({ run, assignees, onAssign }: { run: Run; assignees: Record<string, string>; onAssign: (task: string, member: string) => void }) {
  const view = run.teamView;
  if (!view) return null;
  return (
    <div className="rn-team" aria-label="The team">
      <h4>Who does what</h4>
      <ul className="rn-members">
        {view.members.map((m) => (
          <li key={m.name} data-member={m.name} data-ready={m.ready ? "yes" : "no"}>
            <strong>{m.name}</strong> <span className="rn-none">{m.worker}{m.model ? ` on ${m.model}` : ""}</span>
            <div className="rn-none">{m.goodFor}</div>
            {!m.ready && <div className="rn-member-why" data-member-why={m.name}>cannot run: {m.why}</div>}
          </li>
        ))}
      </ul>
      <ul className="rn-assign" aria-label="Assignee of each task">
        {run.tasks.map((t) => (
          <li key={t.id} data-assign-row={t.id}>
            <span className="rn-id">{t.id}</span> <span className="rn-class-title">{t.title}</span>
            <Select aria-label={`Assignee of ${t.id}`} value={assignees[t.id] ?? t.team?.assignee ?? ""} onChange={(e) => onAssign(t.id, e.target.value)}>
              {view.members.map((m) => (
                <option key={m.name} value={m.name}>{m.ready ? m.name : `${m.name} (cannot run)`}</option>
              ))}
            </Select>
            {t.team?.by === "owner" && <span className="rn-none"> set by you</span>}
          </li>
        ))}
      </ul>
      {view.problems.length > 0 && (
        <ul className="rn-problems" aria-label="What holds the approval">
          {view.problems.map((p) => <li key={p}>{p}</li>)}
        </ul>
      )}
      <p className="rn-none">A member never reviews work of its own tool: the engine picks the reviewer for each round.</p>
    </div>
  );
}

/** Who wrote and reviewed a task, and the owner's Reassign for a task that waits, is parked, failed or needs him. */
export function WhoCell({ run, task, onChanged, onError }: { run: Run; task: Task; onChanged: (r: Run) => void; onError: (m: string) => void }) {
  const members = run.teamView?.members ?? [];
  const team = task.team;
  const [pick, setPick] = useState("");
  const [busy, setBusy] = useState(false);
  if (!team) return null;
  const can = (run.state === "working" || run.state === "parked") && ["waiting", "parked", "needs_owner", "failed"].includes(task.state);
  const others = members.filter((m) => m.name !== team.assignee);
  const moved = team.reassigned ?? [];
  return (
    <div className="rn-who" data-who={task.id}>
      <span title="written by -> reviewed by">{whoLine(task)}</span>
      {team.join ? <div className="rn-none" data-joined={task.id}>joined ({team.join.how})</div> : task.state === "done" ? <div className="rn-none">not joined</div> : null}
      {moved.length > 0 && <div className="rn-none">reassigned: {moved.map((r) => `${r.from} -> ${r.to}`).join(", ")}</div>}
      {can && others.length > 0 && (
        <div className="rn-reassign">
          <Select aria-label={`Reassign ${task.id} to`} value={pick} onChange={(e) => setPick(e.target.value)}>
            <option value="">another member</option>
            {others.map((m) => (
              <option key={m.name} value={m.name} disabled={!m.ready}>{m.ready ? m.name : `${m.name} (cannot run)`}</option>
            ))}
          </Select>
          <button
            type="button"
            disabled={busy || pick === ""}
            onClick={() => {
              setBusy(true);
              runsApi.assign(run.id, task.id, pick).then(
                (r) => {
                  onChanged(r);
                  onError("");
                  setPick("");
                },
                (e) => onError(errorMessage(e)),
              ).finally(() => setBusy(false));
            }}
          >
            Reassign
          </button>
        </div>
      )}
    </div>
  );
}

/** The run's branch: its name and tip, the tasks joined in order, the ones not joined, and the owner's commands (printed, never run). */
export function JoinedBranch({ run }: { run: Run }) {
  if (!run.teamView && !run.joined) return null;
  const j = run.joined;
  const missing = run.tasks.filter((t) => !t.team?.join);
  const base = run.base?.branch ?? "HEAD";
  return (
    <section className="rn-joined" aria-label="The run's branch">
      <h3>The run's branch</h3>
      {j ? (
        <>
          <p><code>{j.branch}</code> at <code>{j.tip.slice(0, 8)}</code>, from <code>{j.base.slice(0, 8)}</code></p>
          <ol className="rn-joined-tasks">
            {j.tasks.map((t) => <li key={t.task} data-joined-task={t.task}><span className="rn-id">{t.task}</span> {t.how}</li>)}
          </ol>
          <pre className="rn-commands">{`git log --oneline ${j.base.slice(0, 8)}..${j.branch}\ngit push -u origin ${j.branch}\ngh pr create --base ${base} --head ${j.branch}`}</pre>
        </>
      ) : (
        <p className="rn-none">Nothing is joined yet: a task goes into the run's branch when its review passed.</p>
      )}
      {missing.length > 0 && <p className="rn-none">Not joined: {missing.map((t) => `${t.id} (${t.state.replace("_", " ")})`).join(", ")}</p>}
      <p className="rn-none">KAgent never pushes or merges into your branches.</p>
    </section>
  );
}
