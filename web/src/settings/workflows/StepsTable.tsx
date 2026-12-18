// A definition's steps, read-only (workflows.md section 12.5): the detail of a shipped or an own workflow.
import type { Step } from "./api";

function extras(s: Step): string {
  const parts: string[] = [];
  if (s.gate === "owner") parts.push("you approve the plan");
  if (s.for_each) parts.push("for each task");
  if (s.parallel && s.parallel > 1) parts.push(`${s.parallel} at once`);
  if (s.on_changes) parts.push(`findings go back to ${s.on_changes.back_to}, ${s.on_changes.max_rounds} round${s.on_changes.max_rounds === 1 ? "" : "s"}, then you decide`);
  if (s.hard) parts.push(`hard tasks go to ${s.hard.worker.profile}${s.hard.worker.kind === "coder" ? " (coding agent)" : ""}${s.hard.model ? `, ${s.hard.model}` : ""}`);
  if (s.do === "summary") parts.push("writes the report");
  if (s.do === "push") parts.push(`pushes each done task's branch to ${s.remote ?? "origin"}, each push asks you`);
  if (s.do === "pull_request") parts.push("opens a pull request for each pushed branch, each asks you");
  return parts.join("; ");
}

export default function StepsTable({ steps }: { steps: Step[] }) {
  return (
    <div className="wf-table-wrap">
      <table className="wf-table" aria-label="Steps">
        <thead>
          <tr>
            <th>#</th>
            <th>Step</th>
            <th>Role</th>
            <th>Worker</th>
            <th>Model</th>
            <th>Notes</th>
          </tr>
        </thead>
        <tbody>
          {steps.map((s, i) => (
            <tr key={s.id} data-step={s.id}>
              <td>{i + 1}</td>
              <td>{s.id}</td>
              <td>{s.role}</td>
              <td>{s.worker ? `${s.worker.profile}${s.worker.kind === "coder" ? " (coding agent)" : ""}` : "-"}</td>
              <td>{s.worker ? (s.model ?? (s.worker.kind === "coder" ? "its profile's" : "the profile's")) : "-"}</td>
              <td>{extras(s)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
