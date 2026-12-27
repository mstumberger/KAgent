// The schedule of a workflow (workflows.md section 12.4): when, the goal, the folder, a switch, and the last runs. The schedule is a
// task of kind `workflow` in the tasks module, so it also shows on the Tasks page.
import { useState, type FormEvent } from "react";
import { setPlace, setView } from "../../store";
import { Badge, GroupCard, Toggle } from "../ui";
import { DEFAULT_POLICY, tasksApi, type Policy } from "../../views/tasks/api";
import Decisions from "../../views/tasks/Decisions";
import PolicyFields from "../../views/tasks/PolicyFields";
import "../../views/tasks/tasks.css";
import { workflowsApi, type Schedule } from "./api";

const when = (iso: string | null) => (iso ? new Date(iso).toLocaleString([], { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "-");
const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

function Runs({ schedule }: { schedule: Schedule }) {
  if (schedule.runs.length === 0) return <p className="hint">No run yet.</p>;
  return (
    <ul className="wf-runs" aria-label="Last runs">
      {schedule.runs.map((r) => (
        <li key={r.at} data-status={r.status}>
          <span className="wf-run-at">{when(r.at)}</span>
          <Badge tone={r.status === "ok" ? "ok" : r.status === "running" ? "accent" : "bad"}>{r.status}</Badge>
          <span className="wf-run-result">{r.result ?? ""}</span>
          {r.runId && (
            <button
              type="button"
              className="link"
              onClick={() => {
                setView("runs");
                setPlace(r.runId ?? null);
              }}
            >
              Open {r.runId} {r.runState ? `(${r.runState.replace(/_/g, " ")})` : "(gone)"}
            </button>
          )}
        </li>
      ))}
    </ul>
  );
}

interface Props {
  name: string;
  schedule: Schedule | null;
  onChanged: (message: string) => void;
}

export default function ScheduleCard({ name, schedule, onChanged }: Props) {
  const [text, setText] = useState(schedule?.scheduleText ?? "");
  const [goal, setGoal] = useState(schedule?.goal ?? "");
  const [project, setProject] = useState(schedule?.project ?? "");
  const [enabled, setEnabled] = useState(schedule?.enabled ?? true);
  const [policy, setPolicy] = useState<Policy>(schedule?.policy ?? DEFAULT_POLICY);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [confirmRemove, setConfirmRemove] = useState(false);

  const run = async (what: () => Promise<unknown>, done: string) => {
    setBusy(true);
    setError("");
    try {
      await what();
      onChanged(done);
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const save = (e: FormEvent) => {
    e.preventDefault();
    void run(() => workflowsApi.putSchedule(name, { schedule: text, goal, project, enabled, policy }), schedule ? "Schedule saved" : "Schedule made");
  };
  const flip = (on: boolean) => {
    setEnabled(on);
    // An existing schedule switches at once; a new one is switched on when it is saved.
    if (schedule) void run(() => tasksApi.update(schedule.id, { enabled: on }), on ? "Schedule on" : "Schedule off");
  };

  return (
    <GroupCard title="Schedule" description="Starts a run of this workflow on its own. It is also a task on the Tasks page, where it can be switched off. A time that does not start a run is listed with its reason.">
      <form className="ui-form wf-schedule" onSubmit={save} aria-label={`Schedule of ${name}`}>
        {schedule?.problem && (
          <p className="sb-error" role="alert" data-error="problem">
            It does not run: {schedule.problem}
          </p>
        )}
        <div className="row wf-schedule-switch">
          <Toggle checked={enabled} onChange={flip} label={enabled ? "On" : "Off"} disabled={busy} />
          {schedule && enabled && schedule.nextRun && <span className="hint">Next: {when(schedule.nextRun)}</span>}
        </div>
        <label className="ui-field">
          <span className="ui-field-label">When</span>
          <input value={text} placeholder="weekdays 08:30" aria-label="Schedule" onChange={(e) => setText(e.target.value)} />
          <span className="hint">In words ("weekdays 08:30", "every monday 09:00", "every 6 hours") or a cron line ("0 9 * * 1-5").</span>
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Goal</span>
          <textarea rows={3} value={goal} aria-label="Goal" onChange={(e) => setGoal(e.target.value)} />
          <span className="hint">What each run is asked to do: the same text every time.</span>
        </label>
        <label className="ui-field">
          <span className="ui-field-label">Project folder</span>
          <input value={project} placeholder="/home/me/code/project" aria-label="Project folder" onChange={(e) => setProject(e.target.value)} />
        </label>
        <PolicyFields value={policy} onChange={setPolicy} />
        {error && (
          <p className="sb-error" role="alert" data-error="schedule">
            {error}
          </p>
        )}
        <div className="row">
          <button className="primary" type="submit" disabled={busy || !text.trim() || !goal.trim() || !project.trim()}>
            {schedule ? "Save schedule" : "Make schedule"}
          </button>
          {schedule && (
            <button type="button" className="danger" disabled={busy} onClick={() => setConfirmRemove(true)}>
              Remove schedule
            </button>
          )}
        </div>
      </form>
      {schedule && <Runs schedule={schedule} />}
      {schedule && <Decisions list={schedule.decisions ?? []} />}
      {confirmRemove && (
        <div className="wf-confirm" role="alertdialog" aria-label="Remove the schedule">
          <p>Remove the schedule of {name}? Runs that started from it go on.</p>
          <div className="row">
            <button type="button" onClick={() => setConfirmRemove(false)}>
              Cancel
            </button>
            <button
              type="button"
              className="danger"
              onClick={() => {
                setConfirmRemove(false);
                void run(() => workflowsApi.removeSchedule(name), "Schedule removed");
              }}
            >
              Remove
            </button>
          </div>
        </div>
      )}
    </GroupCard>
  );
}
