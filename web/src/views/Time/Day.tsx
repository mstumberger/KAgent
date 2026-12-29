// The Day mode: the recorded blocks with their evidence, the planned rows of the day file (editable), and what Jira has (read only).
import { useCallback, useEffect, useState } from "react";
import { events } from "../../events";
import { clock, duration } from "../../tracker";
import { errorText, isConflict, jiraWorklogs, readDay, saveDay, type DayBody, type DayBlock, type JiraRead } from "./api";
import JiraDay from "./JiraDay";
import Review from "./Review";
import Rows from "./Rows";
import { blockToRow, isLogged, overlapping, problem, rowSeconds, type Row } from "./model";

const KIND: Record<string, string> = { work: "Work", outside: "Outside work", excluded: "Excluded" };

function Blocks({ blocks, unplaced, slotMin, onPlan }: { blocks: DayBlock[]; unplaced: DayBody["unplaced"]; slotMin: number; onPlan: (b: DayBlock) => void }) {
  if (blocks.length === 0) return <p className="hint" data-testid="time-no-blocks">Nothing was recorded this day.</p>;
  return (
    <ul className="time-blocks" data-testid="time-blocks">
      {blocks.map((b) => (
        <li key={`${b.start}-${b.kind}`} className={`time-block ${b.kind}`} data-testid="time-block">
          <div className="time-block-head">
            <span className="time-when">
              {clock(b.start)} - {clock(b.end)}
            </span>
            <span>{duration(b.seconds)}</span>
            <span className="time-kind">{KIND[b.kind] ?? b.kind}</span>
            {b.kind === "work" && (
              <span className="time-ticket" data-testid="time-block-ticket">
                {b.notWork ? "not work" : (b.ticket ?? "no ticket")}
                {b.ticket && b.source ? ` (${b.source})` : ""}
              </span>
            )}
            {b.project && <span className="hint">{b.project}</span>}
            {b.kind === "work" && b.ticket && !b.notWork && (
              <button data-testid="time-plan-block" title={`Add a row for this block, rounded to ${slotMin} minutes`} onClick={() => onPlan(b)}>
                Plan this block
              </button>
            )}
          </div>
          {(b.items?.length ?? 0) > 0 && (
            <details>
              <summary>{b.items!.length} from other tools</summary>
              <ul className="time-items">
                {b.items!.map((it) => (
                  <li key={it.id}>
                    <span className="time-src">{it.source}</span> {it.title} {it.detail && <span className="hint">{it.detail}</span>}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </li>
      ))}
      {unplaced.length > 0 && (
        <li className="time-block" data-testid="time-unplaced">
          <details>
            <summary>{unplaced.length} not in a block</summary>
            <ul className="time-items">
              {unplaced.map((it) => (
                <li key={it.id}>
                  <span className="time-src">{it.source}</span> {it.title}
                </li>
              ))}
            </ul>
          </details>
        </li>
      )}
    </ul>
  );
}

export default function Day({ date, review = false }: { date: string; review?: boolean }) {
  const [day, setDay] = useState<DayBody | null>(null);
  const [rows, setRows] = useState<Row[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [conflict, setConflict] = useState(false);
  const [saving, setSaving] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [jira, setJira] = useState<JiraRead | "loading">("loading");

  const load = useCallback(
    (keepDraft = false) => {
      readDay(date).then(
        (d) => {
          setDay(d);
          setError(null);
          setConflict(false);
          if (!keepDraft) {
            setRows(d.rows);
            setDirty(false);
          }
        },
        (e) => setError(errorText(e)),
      );
      setJira("loading");
      void jiraWorklogs(`date=${date}`).then(setJira);
    },
    [date],
  );

  useEffect(() => {
    setDay(null);
    load();
  }, [load]);
  useEffect(() => {
    // Recorded blocks move while the tracker runs; a draft the owner is editing is kept.
    return events.on((ev) => {
      if (ev.type === "trackerChanged") readDay(date).then((d) => setDay((old) => (old && dirty ? { ...d, rows: old.rows, version: old.version } : d)), () => {});
    });
  }, [date, dirty]);

  const edit = (next: Row[]) => {
    setRows(next);
    setDirty(true);
  };
  const bad = problem(rows);
  const save = () => {
    if (!day) return;
    setSaving(true);
    saveDay(date, day.version, rows).then(
      (d) => {
        setDay(d);
        setRows(d.rows);
        setDirty(false);
        setSaving(false);
        setError(null);
      },
      (e) => {
        setSaving(false);
        if (isConflict(e)) setConflict(true);
        else setError(errorText(e));
      },
    );
  };

  if (error && !day) return <p className="time-error" role="alert" data-testid="time-error">{error}</p>;
  if (!day) return <p className="hint" data-testid="time-loading">Loading...</p>;
  const planned = rows.reduce((n, r) => n + rowSeconds(r), 0);
  const short = Math.max(0, day.targetSeconds - planned);
  const overlaps = overlapping(rows);
  return (
    <div className="time-day" data-testid="time-day">
      <div className="time-totals" data-testid="time-totals">
        <span>Recorded <strong data-testid="time-recorded">{duration(day.recordedSeconds)}</strong></span>
        <span>Planned <strong data-testid="time-planned">{duration(planned)}</strong></span>
        <span>Target <strong>{duration(day.targetSeconds)}</strong></span>
        {day.workDay && <span data-testid="time-short">{short > 0 ? `${duration(short)} short of the target (never padded)` : "Target reached"}</span>}
        {!day.trackerOn && <span className="hint">The time tracker is off.</span>}
      </div>
      <h3>Recorded</h3>
      <Blocks blocks={day.blocks} unplaced={day.unplaced} slotMin={day.slotMin} onPlan={(b) => {
        const r = blockToRow(b, day.slotMin);
        if (r) edit([...rows, r]);
      }} />
      <h3>Planned worklog</h3>
      {!day.folder.set ? (
        <p className="hint" data-testid="time-no-folder">No work log folder is set. Choose one in Settings, Time tracker, Jira, Work log files: the planned rows are kept there, one file a day.</p>
      ) : (
        <>
          <Rows rows={rows} slotMin={day.slotMin} onChange={edit} jiraConnected={jira !== "loading" && jira.ok} editLogged={day.logging} />
          {overlaps.length > 0 && <p className="hint" data-testid="time-overlap">Rows {overlaps.join(", ")} overlap the row before them in time.</p>}
          {bad && dirty && <p className="time-error" data-testid="time-problem">{bad}</p>}
          {conflict && (
            <p className="time-error" role="alert" data-testid="time-conflict">
              The file changed on disk since you opened it. <button onClick={() => load()}>Reload the day</button> (your edits here are dropped).
            </p>
          )}
          {error && <p className="time-error" role="alert" data-testid="time-error">{error}</p>}
          <div className="row">
            <button className="primary" data-testid="time-save" disabled={!dirty || !!bad || saving || conflict} onClick={save}>
              {saving ? "Saving..." : "Save"}
            </button>
            <button data-testid="time-add-row" onClick={() => edit([...rows, { start: "09:00", end: "09:15", issue: "", comment: "", estimated: true, evidence: "" }])}>
              Add a row
            </button>
            {dirty && <button onClick={() => load()}>Discard changes</button>}
            {rows.some(isLogged) && <span className="hint">{day.logging ? "Rows with a Jira id are logged: Edit one, save, then update it in Jira below." : "Rows with a Jira id are logged: they are not edited here."}</span>}
          </div>
          <h3>Review and log</h3>
          {day.logging ? (
            <Review
              key={date}
              date={date}
              day={day}
              dirty={dirty}
              jira={jira}
              focus={review}
              onDone={(d) => {
                setDay(d);
                setRows(d.rows);
                setDirty(false);
                setJira("loading");
                void jiraWorklogs(`date=${date}`).then(setJira);
              }}
            />
          ) : (
            <p className="hint" data-testid="time-logging-off">Logging to Jira is off. Switch it on in Settings, Time tracker, Jira, Logging to Jira.</p>
          )}
        </>
      )}
      <h3>In Jira</h3>
      <JiraDay read={jira} planned={rows} />
    </div>
  );
}
