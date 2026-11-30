// "In Jira for this day": what the backend has, read only, beside the planned rows. Every text from Jira is shown as text.
import { duration } from "../../tracker";
import { type JiraRead } from "./api";
import { clockOf } from "./jiraText";
import { rowSeconds, type Row } from "./model";

export const STATE_WORDS: Record<string, string> = {
  jira_not_configured: "No Jira backend is connected. Set one up in Settings, Time tracker, Jira.",
  jira_refused: "The credential was refused. Enter it again in Settings, Time tracker, Jira.",
};

export default function JiraDay({ read, planned }: { read: JiraRead | "loading"; planned: Row[] }) {
  if (read === "loading") return <p className="hint" data-testid="jira-loading">Asking Jira...</p>;
  if (!read.ok) {
    return (
      <p className={read.code === "jira_not_configured" ? "hint" : "time-error"} data-testid="jira-state" data-code={read.code}>
        {STATE_WORDS[read.code] ?? read.message}
      </p>
    );
  }
  const total = read.worklogs.reduce((n, w) => n + w.seconds, 0);
  const plannedS = planned.reduce((n, r) => n + rowSeconds(r), 0);
  if (read.worklogs.length === 0) return <p className="hint" data-testid="jira-empty">Nothing is logged in Jira for this day (via {read.backend}).</p>;
  return (
    <div data-testid="jira-day">
      <table className="time-rows">
        <thead>
          <tr>
            <th>Ticket</th>
            <th>Start</th>
            <th>Length</th>
            <th>Comment</th>
          </tr>
        </thead>
        <tbody>
          {read.worklogs.map((w) => (
            <tr key={w.id} data-testid="jira-row">
              <td title={w.title}>{w.issue}</td>
              <td>{clockOf(w.start)}</td>
              <td>{duration(w.seconds)}</td>
              <td>{w.comment}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="hint" data-testid="jira-total">
        In Jira {duration(total)} (via {read.backend}); planned {duration(plannedS)}.
      </p>
    </div>
  );
}
