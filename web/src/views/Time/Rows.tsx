// The planned rows of a day: ticket, start, end, duration, comment, estimated. A row with a worklog id is logged and read only.
import { useEffect, useState } from "react";
import { duration } from "../../tracker";
import { searchIssues, type JiraIssue } from "./api";
import { isKey, isLogged, rowSeconds, type Row } from "./model";

/** The ticket field: a key typed in, with the owner's Jira issues offered while a backend is connected. */
function IssueInput({ value, onChange, connected, n }: { value: string; onChange: (v: string) => void; connected: boolean; n: number }) {
  const [found, setFound] = useState<JiraIssue[]>([]);
  useEffect(() => {
    if (!connected) return;
    const t = setTimeout(() => {
      searchIssues(value.trim()).then((r) => setFound(r.issues), () => setFound([]));
    }, 250);
    return () => clearTimeout(t);
  }, [value, connected]);
  const id = `time-issues-${n}`;
  return (
    <>
      <input aria-label={`Row ${n + 1} ticket`} data-testid="row-issue" list={connected ? id : undefined} value={value} className={value && !isKey(value) ? "bad" : ""} onChange={(e) => onChange(e.target.value.toUpperCase())} style={{ width: 110 }} />
      {connected && (
        <datalist id={id}>
          {found.map((i) => (
            <option key={i.key} value={i.key}>
              {i.title}
            </option>
          ))}
        </datalist>
      )}
    </>
  );
}

export default function Rows({ rows, slotMin, onChange, jiraConnected, editLogged = false }: { rows: Row[]; slotMin: number; onChange: (rows: Row[]) => void; jiraConnected: boolean; editLogged?: boolean }) {
  // A logged row opens for an edit of its times and comment by its Edit button (logging on only); its ticket stays (section 13.5).
  const [open, setOpen] = useState<Set<number>>(new Set());
  if (rows.length === 0) return <p className="hint" data-testid="time-no-rows">No planned rows for this day.</p>;
  const set = (i: number, patch: Partial<Row>) => onChange(rows.map((r, k) => (k === i ? { ...r, ...patch } : r)));
  return (
    <table className="time-rows" data-testid="time-rows">
      <thead>
        <tr>
          <th>Ticket</th>
          <th>Start</th>
          <th>End</th>
          <th>Length</th>
          <th>Comment</th>
          <th title="Estimated: not backed by what the tracker saw">Est.</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {rows.map((r, i) => {
          const locked = isLogged(r) && !(editLogged && open.has(i));
          const logged = isLogged(r);
          const s = rowSeconds(r);
          return (
            <tr key={i} className={logged ? "logged" : ""} data-testid="time-row">
              <td>
                {logged ? <span data-testid="row-issue-ro">{r.issue}</span> : <IssueInput n={i} value={r.issue} connected={jiraConnected} onChange={(v) => set(i, { issue: v })} />}
              </td>
              <td>{locked ? r.start : <input aria-label={`Row ${i + 1} start`} data-testid="row-start" value={r.start} onChange={(e) => set(i, { start: e.target.value })} style={{ width: 60 }} />}</td>
              <td>{locked ? r.end : <input aria-label={`Row ${i + 1} end`} data-testid="row-end" value={r.end} onChange={(e) => set(i, { end: e.target.value })} style={{ width: 60 }} />}</td>
              <td data-testid="row-length" title={`Slots of ${slotMin} minutes`}>{s > 0 ? duration(s) : "-"}</td>
              <td>{locked ? r.comment : <input aria-label={`Row ${i + 1} comment`} data-testid="row-comment" value={r.comment} onChange={(e) => set(i, { comment: e.target.value })} style={{ width: "100%" }} />}</td>
              <td>{locked ? "" : <input type="checkbox" aria-label={`Row ${i + 1} estimated`} checked={r.estimated} onChange={(e) => set(i, { estimated: e.target.checked })} />}</td>
              <td>
                {logged ? (
                  <span className="hint" data-testid="row-logged" title="Logged in Jira">
                    in Jira #{String(r.worklogId)}
                    {editLogged && locked && (
                      <button aria-label={`Edit row ${i + 1}`} data-testid="row-edit" onClick={() => setOpen(new Set(open).add(i))}>
                        Edit
                      </button>
                    )}
                  </span>
                ) : (
                  <button aria-label={`Delete row ${i + 1}`} data-testid="row-delete" onClick={() => onChange(rows.filter((_, k) => k !== i))}>
                    Delete
                  </button>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
