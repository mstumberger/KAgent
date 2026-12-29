// The Month mode: per day what was recorded, what is planned and what Jira has; a click opens the day.
import { useEffect, useState } from "react";
import { duration } from "../../tracker";
import { errorText, jiraWorklogs, readMonth, type JiraRead, type MonthBody } from "./api";
import { STATE_WORDS } from "./JiraDay";
import { localDate } from "./model";

const cell = (s: number | null) => (s === null ? "-" : s > 0 ? duration(s) : "");

export default function Month({ month, onOpen }: { month: string; onOpen: (date: string) => void }) {
  const [data, setData] = useState<MonthBody | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [jira, setJira] = useState<JiraRead | "loading">("loading");
  useEffect(() => {
    let live = true;
    setData(null);
    setError(null);
    setJira("loading");
    readMonth(month).then(
      (d) => live && setData(d),
      (e) => live && setError(errorText(e)),
    );
    void jiraWorklogs(`month=${month}`).then((r) => live && setJira(r));
    return () => {
      live = false;
    };
  }, [month]);
  if (error) return <p className="time-error" role="alert" data-testid="time-error">{error}</p>;
  if (!data) return <p className="hint" data-testid="time-loading">Loading...</p>;
  const logged: Record<string, number> = {};
  if (jira !== "loading" && jira.ok) for (const w of jira.worklogs) logged[localDate(w.start)] = (logged[localDate(w.start)] ?? 0) + w.seconds;
  const jiraOk = jira !== "loading" && jira.ok;
  const jiraTotal = Object.values(logged).reduce((a, b) => a + b, 0);
  return (
    <div data-testid="time-month">
      <p className="hint" data-testid="month-jira-state">
        {jira === "loading" ? "Asking Jira..." : jira.ok ? `Jira hours from ${jira.backend}.` : (STATE_WORDS[jira.code] ?? jira.message)}
      </p>
      {!data.folder.set && <p className="hint" data-testid="time-no-folder">No work log folder is set: planned rows are empty. Choose one in Settings, Time tracker, Jira.</p>}
      <table className="time-rows time-month" data-testid="month-table">
        <thead>
          <tr>
            <th>Day</th>
            <th>Recorded</th>
            <th>Planned</th>
            <th>In Jira</th>
            <th>Unlogged rows</th>
          </tr>
        </thead>
        <tbody>
          {data.days.map((d) => {
            const j = jiraOk ? (logged[d.date] ?? 0) : null;
            const missing = d.workDay && d.plannedSeconds === 0 && d.recordedSeconds === 0 && (j ?? 0) === 0;
            return (
              <tr key={d.date} className={`${d.workDay ? "" : "off"}${missing ? " missing" : ""}`} data-testid="month-day" data-date={d.date} tabIndex={0} onClick={() => onOpen(d.date)} onKeyDown={(e) => e.key === "Enter" && onOpen(d.date)}>
                <td>{new Date(d.date + "T12:00:00").toLocaleDateString([], { weekday: "short", day: "numeric" })}</td>
                <td>{cell(d.recordedSeconds)}</td>
                <td>{cell(d.plannedSeconds)}</td>
                <td data-testid="month-jira">{j === null ? "-" : j > 0 ? duration(j) : ""}</td>
                <td>{d.unloggedRows > 0 ? d.unloggedRows : ""}</td>
              </tr>
            );
          })}
        </tbody>
        <tfoot>
          <tr data-testid="month-totals">
            <td>Total</td>
            <td>{cell(data.totals.recordedSeconds)}</td>
            <td>{cell(data.totals.plannedSeconds)}</td>
            <td>{jiraOk ? duration(jiraTotal) : "-"}</td>
            <td>{data.totals.unloggedRows || ""}</td>
          </tr>
          <tr>
            <td colSpan={5} className="hint" data-testid="month-target">
              Target for the work days: {duration(data.totals.targetSeconds)}
              {jiraOk ? `; in Jira ${Math.round((jiraTotal / Math.max(1, data.totals.targetSeconds)) * 100)}%` : ""}.
            </td>
          </tr>
        </tfoot>
      </table>
    </div>
  );
}
