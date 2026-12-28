// What a schedule does with a time that cannot simply start a run (automations.md section 10): the rows of the task form and of a
// workflow's Schedule card, and the editor in a task's row.
import { useState } from "react";
import Select from "../../settings/Select";
import { DEFAULT_POLICY, type Policy, type Task } from "./api";

const MAX_MINUTES = 10080;

/** `events`: the policy of an event trigger, which has no time to miss. */
export default function PolicyFields({ value, onChange, events = false }: { value: Policy; onChange: (policy: Policy) => void; events?: boolean }) {
  const set = <K extends keyof Policy>(key: K, v: Policy[K]) => onChange({ ...value, [key]: v });
  return (
    <div className="task-policy schedule-policy">
      {!events && (
        <label>
          If a time is missed
          <Select aria-label="If a time is missed" value={value.missed} onChange={(e) => set("missed", e.target.value as Policy["missed"])}>
            <option value="skip">Skip it</option>
            <option value="catch_up_one">Run once when possible</option>
          </Select>
        </label>
      )}
      <label>
        If the last run still goes
        <Select aria-label="If the last run still goes" value={value.overlap} onChange={(e) => set("overlap", e.target.value as Policy["overlap"])}>
          <option value="skip">{events ? "Skip the event" : "Skip this time"}</option>
          <option value="queue_one">Run once after it</option>
        </Select>
      </label>
      <label>
        Wait at least after the last run
        <span className="task-timeout-row">
          <input
            type="number"
            className="task-timeout"
            aria-label="Minutes to wait after the last run"
            min={0}
            max={MAX_MINUTES}
            step={1}
            value={Math.round(value.cooldownSec / 60)}
            onChange={(e) => set("cooldownSec", Math.min(MAX_MINUTES, Math.max(0, Math.floor(Number(e.target.value) || 0))) * 60)}
          />
          min
        </span>
      </label>
      <label>
        Counted from when it
        <Select aria-label="Counted from" value={value.cooldownFrom} onChange={(e) => set("cooldownFrom", e.target.value as Policy["cooldownFrom"])}>
          <option value="start">started</option>
          <option value="finish">finished</option>
        </Select>
      </label>
      <label className="schedule-policy-check">
        <input type="checkbox" checked={value.failedCounts} onChange={(e) => set("failedCounts", e.target.checked)} />A failed run counts
      </label>
    </div>
  );
}

/** The policy of a task in its row, saved by its own button. */
export function PolicyEditor({ task, onSave }: { task: Task; onSave: (policy: Policy) => void }) {
  const [policy, setPolicy] = useState<Policy>(task.policy ?? DEFAULT_POLICY);
  return (
    <details className="schedule-policy-editor">
      <summary>Missed times, overlap and pause</summary>
      <PolicyFields value={policy} onChange={setPolicy} />
      <button type="button" onClick={() => onSave(policy)}>
        Save policy
      </button>
    </details>
  );
}
