// The scorecard (workflows.md section 18): facts counted from the runs that ended, per role, worker and model. Counts and sums only, each
// with the number of tasks it comes from; a group under the sample floor says "too few to compare". No score, no rank, no price. Reset is the
// owner's, behind a confirm.
import { useEffect, useState } from "react";
import { Confirm, GroupCard } from "../ui";
import Select from "../Select";
import { workflowsApi, type ScoreGroup, type Scorecard as Data } from "./api";
import { modelWord, of, per, reported, since, tokens, unitOf, minutes } from "./scoreModel";

const ROLES: { role: ScoreGroup["role"]; title: string }[] = [
  { role: "planner", title: "Planners" },
  { role: "implementer", title: "Implementers" },
  { role: "reviewer", title: "Reviewers" },
];

function Cells({ g }: { g: ScoreGroup }) {
  const tok = tokens(g);
  const usage = (
    <>
      <td data-col="requests">{reported(g.requests, g.requestsRows, g.tasks, g.role === "planner" ? "plan" : "task")}</td>
      <td data-col="tokens">{reported(tok, g.tokensRows, g.tasks, g.role === "planner" ? "plan" : "task")}</td>
      <td data-col="time">{minutes(g.seconds, g.tasks)}</td>
    </>
  );
  if (g.role === "planner") {
    return (
      <>
        <td data-col="plans">{g.rounds} written, {g.changesReceived} rejected by you</td>
        <td data-col="tasks">{g.plannedDone} of {g.planned} planned tasks done</td>
        {usage}
      </>
    );
  }
  if (g.role === "reviewer") {
    return (
      <>
        <td data-col="verdicts">{g.rounds} verdicts: {g.passesGiven} pass, {g.changesReceived} changes</td>
        <td data-col="ended">{g.done + g.accepted} done, {g.failed + g.dropped + g.stopped} not</td>
        {usage}
      </>
    );
  }
  return (
    <>
      <td data-col="ended">{g.done} done, {g.accepted} accepted, {g.failed} failed, {g.dropped} dropped, {g.stopped} stopped</td>
      <td data-col="first-pass">{of(g.firstPass, g.tasks)} passed at round 1; {per(g.rounds, g.tasks, "task")} rounds; {g.changesReceived} reviewer changes</td>
      <td data-col="checks">{g.checksRun === 0 ? "no checks run" : `${of(g.checksFailed, g.checksRun)} required checks failed`}</td>
      <td data-col="attempts">{g.retries} retries ({g.autoRetries} by itself); parks {g.limitParks} limit, {g.budgetParks} budget, {g.stalls} stalled{g.continuedOtherModel > 0 ? `; ${g.continuedOtherModel} continued with another model` : ""}</td>
      {usage}
    </>
  );
}

function Table({ role, title, groups, byClass }: { role: ScoreGroup["role"]; title: string; groups: ScoreGroup[]; byClass: boolean }) {
  if (groups.length === 0) return null;
  const heads: Record<ScoreGroup["role"], string[]> = {
    planner: ["Plans", "Its tasks", "Requests", "Tokens", "Time"],
    reviewer: ["Verdicts", "Tasks it saw", "Requests", "Tokens", "Time"],
    implementer: ["How the tasks ended", "Review", "Checks", "Retries and parks", "Requests", "Tokens", "Time"],
  };
  return (
    <div className="wf-table-wrap">
      <table className="wf-table wf-score" aria-label={title}>
        <thead>
          <tr>
            <th>{title}</th>
            {heads[role].map((h) => (
              <th key={h}>{h}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {groups.map((g) => (
            <tr key={`${g.worker}|${g.model}|${g.class}`} data-score-row="" data-role={g.role} data-worker={g.worker} data-model={g.model} data-class={g.class ?? ""} data-too-few={g.tooFew}>
              <td>
                <div>
                  <strong>{g.worker}</strong>
                </div>
                <div className="hint">{modelWord(g.model)}</div>
                {byClass && g.class && <div className="hint" data-score-class="">{g.class} tasks</div>}
                <div className="wf-score-n" data-score-n="">{unitOf(g)}</div>
                {g.tooFew && (
                  <div className="wf-score-few" data-score-few="">
                    too few to compare
                  </div>
                )}
              </td>
              <Cells g={g} />
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** The card: filters, a table per role, the caveat, Reset. `onChanged` tells the page what happened. */
export default function Scorecard({ onChanged }: { onChanged: (message: string, bad?: boolean) => void }) {
  const [workflow, setWorkflow] = useState("");
  const [days, setDays] = useState(0);
  const [byClass, setByClass] = useState(false);
  const [backtests, setBacktests] = useState(false);
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState("");
  const [tick, setTick] = useState(0);
  const [confirm, setConfirm] = useState(false);
  useEffect(() => {
    let open = true;
    workflowsApi.scorecard({ workflow, days, byClass, backtests }).then(
      (d) => {
        if (open) {
          setData(d);
          setError("");
        }
      },
      (e: unknown) => {
        if (open) setError(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      open = false;
    };
  }, [workflow, days, byClass, backtests, tick]);
  const reset = () => {
    setConfirm(false);
    workflowsApi.resetScorecard().then(
      (r) => onChanged(`Reset the scorecard: ${r.removed} rows removed`),
      (e: unknown) => onChanged(`Resetting failed: ${e instanceof Error ? e.message : String(e)}`, true),
    ).finally(() => setTick((n) => n + 1));
  };
  const groups = data?.groups ?? [];
  return (
    <div className="wf-scorecard" role="region" aria-label="Scorecard" data-scorecard="">
      <GroupCard
        title="Scorecard"
        description={`What your own runs recorded, counted per role, worker and model: tasks, rounds, retries, parks, checks, requests, tokens and time. These are counts, not verdicts. Tasks differ in difficulty and nothing here corrects for it, so use it to look, not to rank. A row of fewer than ${data?.minSamples ?? 5} tasks is too few to compare. No prices.`}
      >
        <div className="wf-score-filters row">
          <label className="ui-field">
            <span className="ui-field-label">Workflow</span>
            <Select value={workflow} aria-label="Scorecard workflow" onChange={(e) => setWorkflow(e.target.value)}>
              <option value="">all workflows</option>
              {(data?.workflows ?? []).map((w) => (
                <option key={w} value={w}>
                  {w}
                </option>
              ))}
            </Select>
          </label>
          <label className="ui-field">
            <span className="ui-field-label">Time window</span>
            <Select value={String(days)} aria-label="Scorecard window" onChange={(e) => setDays(Number(e.target.value))}>
              <option value="0">all time</option>
              <option value="7">last 7 days</option>
              <option value="30">last 30 days</option>
              <option value="90">last 90 days</option>
            </Select>
          </label>
          <label className="ui-toggle-line">
            <input type="checkbox" checked={byClass} aria-label="Split by class" onChange={(e) => setByClass(e.target.checked)} />
            <span>Split by class (routine, hard)</span>
          </label>
          <label className="ui-toggle-line">
            <input type="checkbox" checked={backtests} aria-label="Include backtests" onChange={(e) => setBacktests(e.target.checked)} />
            <span>Include backtests</span>
          </label>
        </div>
        {error && (
          <p className="sb-error" role="alert">
            {error}
          </p>
        )}
        {data && groups.length === 0 && (
          <p className="hint" data-score-empty="">
            Nothing counted yet{workflow || days ? " for this filter" : ""}: the scorecard counts the runs that end from now on.
          </p>
        )}
        {ROLES.map((r) => (
          <Table key={r.role} role={r.role} title={r.title} groups={groups.filter((g) => g.role === r.role)} byClass={byClass} />
        ))}
        {data && data.rows > 0 && (
          <p className="hint" data-score-since="">
            {data.rows} rows since {since(data.since)}
            {data.dropped > 0 ? `; ${data.dropped} older rows were dropped at the cap` : ""}. Kept in KAgent's data folder; deleting a run leaves them; the agent can read the scorecard but never change or reset it.
          </p>
        )}
        <button type="button" className="danger" disabled={!data || data.rows === 0} onClick={() => setConfirm(true)}>
          Reset the scorecard
        </button>
        {confirm && (
          <Confirm
            title="Reset the scorecard?"
            body={`All ${data?.rows ?? 0} rows are removed. Your runs are not touched; the counting starts again with the next run that ends.`}
            confirmLabel="Reset"
            danger
            onCancel={() => setConfirm(false)}
            onConfirm={reset}
          />
        )}
      </GroupCard>
    </div>
  );
}
