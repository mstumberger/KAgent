// Review and log (time-tracker.md section 13.5): the day's saved rows with their state against Jira; the owner ticks rows and asks to log,
// update or delete them; a confirmation lists exactly what will be sent and where; Confirm sends one request for this day. Nothing here
// writes on its own: no button logs without the confirmation, and there is no "log all days".
import { useEffect, useRef, useState } from "react";
import { duration } from "../../tracker";
import { confirmOpen, errorText, logDay, readJiraView, type DayBody, type JiraRead, type LogAction, type LogResult, type LogRow } from "./api";
import { dayName, elapsed, idOf, rowSeconds, rowState, type Row, type RowState } from "./model";

const WORDS: Record<RowState, string> = { proposed: "proposed", logged: "logged", changed: "changed since logged", missing: "not in Jira" };
/** How long the daemon's last answer arms Confirm: under its 120 s, so the page never trusts a word the daemon may have dropped. */
const ARMED_MS = 110_000;
const VERB: Record<LogAction, string> = { log: "Log to Jira", update: "Update in Jira", delete: "Delete from Jira" };
const FITS: Record<LogAction, RowState[]> = { log: ["proposed"], update: ["changed"], delete: ["logged", "changed", "missing"] };
const RESULT: Record<LogResult["state"], string> = { logged: "logged", found: "was already in Jira", updated: "updated", deleted: "deleted", failed: "failed", notTried: "not tried" };

interface Props {
  date: string;
  day: DayBody;
  dirty: boolean;
  jira: JiraRead | "loading";
  focus: boolean;
  onDone: (day: DayBody) => void;
}

export default function Review({ date, day, dirty, jira, focus, onDone }: Props) {
  const rows: Row[] = day.rows;
  const [ticked, setTicked] = useState<Set<number>>(new Set());
  const [ask, setAsk] = useState<LogAction | null>(null);
  const [overCap, setOverCap] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<Map<number, LogResult>>(new Map());
  const [site, setSite] = useState<string | null>(null);
  // The daemon took the word that the confirmation is open (section 13.7.1): only then is Confirm enabled, so a click on it always happens
  // while the desktop tools refuse clicks they cannot place. Each confirmation has its own id (closing it takes back only its own word).
  // Said again every 60 s; the daemon holds a word 120 s, so `armed` lapses 110 s after the last answer (a restarted daemon forgot it) and
  // Confirm waits again until the next one.
  const [armed, setArmed] = useState(false);
  const top = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!ask) return;
    let live = true;
    let lapse: number | undefined;
    const id = `review-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
    const say = () =>
      confirmOpen(id, true).then(
        () => {
          if (!live) return;
          setArmed(true);
          window.clearTimeout(lapse);
          lapse = window.setTimeout(() => { if (live) setArmed(false); }, ARMED_MS);
        },
        () => { if (live) setArmed(false); },
      );
    void say();
    const every = window.setInterval(() => { void say(); }, 60_000);
    return () => {
      live = false;
      window.clearInterval(every);
      window.clearTimeout(lapse);
      setArmed(false);
      confirmOpen(id, false).catch(() => undefined);
    };
  }, [ask]);
  useEffect(() => {
    readJiraView().then((v) => setSite(v.site), () => setSite(""));
  }, [date]);
  useEffect(() => {
    if (focus) top.current?.scrollIntoView({ block: "start" });
  }, [focus]);
  const known = jira !== "loading" && jira.ok ? jira.worklogs : null;
  const state = (r: Row) => rowState(r, known);
  const chosen = (a: LogAction) => [...ticked].filter((i) => rows[i] && FITS[a].includes(state(rows[i]))).sort((x, y) => x - y);
  const toggle = (i: number) => setTicked((t) => {
    const n = new Set(t);
    if (n.has(i)) n.delete(i);
    else n.add(i);
    return n;
  });

  const plan = ask ? chosen(ask) : [];
  const sent: LogRow[] = plan.map((i) => ({ index: i, issue: rows[i].issue, start: rows[i].start, end: rows[i].end, comment: rows[i].comment, ...(idOf(rows[i]) ? { worklogId: idOf(rows[i]) } : {}) }));
  // The day's total in Jira after the call, as the daemon counts it (section 13.3 step 7): the owner's worklogs Jira holds for the day,
  // without those this request updates, plus every row sent, as elapsed time. It is sent as `seenTotalSeconds`.
  const total = plan.reduce((n, i) => n + elapsed(date, rows[i]), 0);
  const replaced = new Set(plan.map((i) => idOf(rows[i])).filter((x): x is string => !!x));
  const held = (known ?? []).filter((w) => !replaced.has(String(w.id))).reduce((n, w) => n + w.seconds, 0);
  const dayTotal = held + total;
  const over = ask !== "delete" && dayTotal > day.dayCapSeconds;

  const confirm = () => {
    if (!ask || site === null) return;
    setBusy(true);
    setError(null);
    logDay(date, { action: ask, version: day.version, site, overCap, seenTotalSeconds: dayTotal, rows: sent }).then(
      (r) => {
        setBusy(false);
        setAsk(null);
        setOverCap(false);
        setTicked(new Set());
        setResults(new Map(r.results.map((x) => [x.index, x])));
        onDone(r.day);
      },
      (e) => {
        setBusy(false);
        setError(errorText(e));
      },
    );
  };

  return (
    <div className="time-review" data-testid="time-review" ref={top}>
      {rows.length === 0 ? (
        <p className="hint">No saved rows to log.</p>
      ) : (
        <table className="time-rows">
          <thead>
            <tr>
              <th />
              <th>Ticket</th>
              <th>Start</th>
              <th>Length</th>
              <th>Comment</th>
              <th>State</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r, i) => {
              const st = state(r);
              const res = results.get(i);
              return (
                <tr key={i} data-testid="review-row" data-state={st}>
                  <td>
                    <input type="checkbox" aria-label={`Select row ${i + 1}`} data-testid="review-tick" checked={ticked.has(i)} disabled={busy} onChange={() => toggle(i)} />
                  </td>
                  <td>{r.issue}</td>
                  <td>{r.start}</td>
                  <td>{duration(rowSeconds(r))}</td>
                  <td className="time-review-comment">{r.comment}</td>
                  <td data-testid="review-state">
                    {WORDS[st]}
                    {idOf(r) ? ` #${idOf(r)}` : ""}
                    {res && (
                      <span className={res.state === "failed" ? "time-error" : "hint"} data-testid="review-result">
                        {" "}
                        ({RESULT[res.state]}{res.message ? `: ${res.message}` : ""})
                      </span>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      <div className="row">
        {(Object.keys(VERB) as LogAction[]).map((a) => (
          <button key={a} className={a === "delete" ? "danger" : a === "log" ? "primary" : ""} data-testid={`review-${a}`} disabled={busy || dirty || chosen(a).length === 0 || !site} onClick={() => setAsk(a)}>
            {VERB[a]}
            {chosen(a).length > 0 ? ` (${chosen(a).length})` : ""}
          </button>
        ))}
        {dirty && <span className="hint" data-testid="review-save-first">Save first: only saved rows are logged.</span>}
        {site === "" && <span className="hint" data-testid="review-no-backend">No Jira backend is connected.</span>}
      </div>
      {ask && (
        <div className="time-confirm" role="dialog" aria-label={VERB[ask]} data-testid="review-confirm">
          <p>
            <strong>{VERB[ask]}</strong>: {plan.length} {plan.length === 1 ? "row" : "rows"} of {dayName(date)} ({date}), {duration(total)}, to <strong data-testid="confirm-site">{site}</strong>.
          </p>
          <table className="time-rows">
            <thead>
              <tr>
                <th>Issue</th>
                <th>Date</th>
                <th>Start</th>
                <th>Length</th>
                <th>{ask === "delete" ? "Worklog" : "Comment"}</th>
              </tr>
            </thead>
            <tbody>
              {sent.map((s) => (
                <tr key={s.index} data-testid="confirm-row">
                  <td>{s.issue}</td>
                  <td>{date}</td>
                  <td>{s.start}</td>
                  <td>{duration(elapsed(date, rows[s.index]))}</td>
                  <td className="time-review-comment">{ask === "delete" ? `#${s.worklogId}` : s.comment}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {over && (
            <label className="time-over" data-testid="confirm-over">
              <input type="checkbox" checked={overCap} onChange={(e) => setOverCap(e.target.checked)} /> This day would have {duration(dayTotal)} in Jira, more than {duration(day.dayCapSeconds)}. Log it anyway.
            </label>
          )}
          {error && <p className="time-error" role="alert" data-testid="confirm-error">{error}</p>}
          <div className="row">
            <button className={ask === "delete" ? "danger" : "primary"} data-testid="confirm-go" disabled={busy || !armed || (over && !overCap)} onClick={confirm}>
              {busy ? "Sending..." : armed ? `Confirm: ${VERB[ask].toLowerCase()}` : "Waiting for KAgent..."}
            </button>
            <button data-testid="confirm-cancel" disabled={busy} onClick={() => { setAsk(null); setError(null); setOverCap(false); }}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
