// The findings of a task with their answers (workflows.md section 27.9): id, severity, where, what, the implementer's answer and the
// state the engine gives it, Reopen beside a declined one, and the reviewer's three axes of the last round. Words of workers are text.
import { useState } from "react";
import { errorMessage, runsApi, type Finding, type Run, type Task } from "./api";

/** The state of a finding in words, as the daemon's `state_word`. */
export function findingState(f: Finding): string {
  if (f.held) return "held: repeat without evidence";
  if (f.answer) return f.answer.kind === "declined" ? "declined (resolved)" : "answered";
  if (f.reopened?.by === "owner") return "reopened";
  return f.severity === "should" ? "should" : "open";
}

function where(f: Finding): string {
  if (!f.file) return "";
  return f.line > 0 ? `${f.file}:${f.line}` : f.file;
}

/** Whether the owner may reopen findings of this task now (section 27.6). */
function canReopen(run: Run, task: Task): boolean {
  return (run.state === "working" || run.state === "parked") && ["needs_owner", "implementing", "in_review", "changes"].includes(task.state);
}

export function TaskFindings({ run, task, onChanged, onError }: { run: Run; task: Task; onChanged: (r: Run) => void; onError: (m: string) => void }) {
  const [busy, setBusy] = useState(false);
  const all = task.rounds.flatMap((r) => r.findings.map((f) => ({ f, round: r.round })));
  const axes = [...task.rounds].reverse().find((r) => r.axes)?.axes;
  const missing = task.rounds[task.rounds.length - 1]?.answersMissing ?? [];
  if (all.length === 0 && !axes) return null;
  const reopen = (id: string) => {
    setBusy(true);
    runsApi.reopen(run.id, task.id, id).then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <details className="rn-findings" data-findings={task.id} open={all.some(({ f }) => findingState(f) === "open" || findingState(f) === "reopened")}>
      <summary>
        Findings: {all.length}
        {all.filter(({ f }) => f.answer?.kind === "declined").length > 0 ? `, ${all.filter(({ f }) => f.answer?.kind === "declined").length} declined` : ""}
      </summary>
      {missing.length > 0 && <p className="rn-finding-missing" data-answers-missing={task.id}>The implementer did not answer {missing.join(", ")}: its return was not accepted.</p>}
      <ul className="rn-finding-list">
        {all.map(({ f, round }, i) => {
          const state = findingState(f);
          return (
            <li key={f.id || `${round}-${i}`} className="rn-finding" data-finding={f.id || ""} data-state={state} data-severity={f.severity}>
              <div className="rn-finding-head">
                {f.id ? <span className="rn-id">{f.id}</span> : null}
                <span className="rn-finding-sev">{f.severity}</span>
                {f.by === "engine" ? <span className="rn-finding-by">KAgent</span> : null}
                {where(f) ? <code className="rn-finding-where">{where(f)}</code> : null}
                <span className="rn-finding-state">{state}</span>
              </div>
              <div className="rn-finding-what">{f.what}</div>
              {f.answer && (
                <div className="rn-finding-answer" data-answer={f.answer.kind}>
                  <strong>{f.answer.kind}</strong> (round {f.answer.round}): {f.answer.why}
                </div>
              )}
              {f.held && <div className="rn-none">{f.held}{f.repeats ? ` (repeats ${f.repeats})` : ""}</div>}
              {!f.held && f.repeats && f.evidence && <div className="rn-none">Reopens {f.repeats} with evidence KAgent verified: {f.evidence.check ? `the check ${f.evidence.check} failed` : `the reviewer's call ${f.evidence.call} failed`}</div>}
              {f.id && f.answer?.kind === "declined" && canReopen(run, task) && (
                <div className="rn-actions">
                  <button type="button" disabled={busy} aria-label={`Reopen ${f.id} of ${task.id}`} onClick={() => reopen(f.id!)}>Reopen</button>
                </div>
              )}
            </li>
          );
        })}
      </ul>
      {axes && (
        <dl className="rn-axes" aria-label={`The reviewer's axes for ${task.id}`}>
          {(["risk", "impact", "attention"] as const).map((k) => (
            <div key={k} data-axis={k} data-level={axes[k].level}>
              <dt>{k}: <span className="rn-axis-level">{axes[k].level}</span></dt>
              <dd>{axes[k].why}</dd>
            </div>
          ))}
        </dl>
      )}
    </details>
  );
}
