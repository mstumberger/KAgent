// The project's checks that KAgent runs itself (workflows.md section 16): the card that asks the owner to approve the exact commands
// of a waiting run, and the results of a task's last round with checks. Output was printed by the project's code: shown as text only
// (React escapes it), collapsed.
import { useState } from "react";
import { errorMessage, runsApi, type CheckOutcome, type CheckResult, type Run, type Task } from "./api";

const OUTCOME: Record<CheckOutcome, string> = {
  passed: "passed",
  failed: "failed",
  timed_out: "timed out",
  signalled: "killed by a signal",
  cancelled: "cancelled",
  refused: "refused",
  not_approved: "not approved",
  error: "could not start",
};

export const outcomeWord = (o: CheckOutcome) => OUTCOME[o];

/** One argument per entry, as it will be passed: quoted so a space or an empty word is visible. */
export function argvText(argv: string[]): string {
  return argv.map((a) => (/^[A-Za-z0-9_./=:,+@%-]+$/.test(a) ? a : `'${a.replace(/'/g, "'\\''")}'`)).join(" ");
}

/** The card of a run that waits for its check commands (section 16.3): every command verbatim, Approve and start, Stop. */
export function ChecksCard({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  const pending = run.pendingChecks ?? [];
  if (run.state !== "awaiting_checks" || pending.length === 0) return null;
  const act = (f: () => Promise<Run>) => {
    setBusy(true);
    f().then(
      (r) => {
        onChanged(r);
        onError("");
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <section className="rn-checks-card" aria-label="Check commands to approve" role="region">
      <h3>Approve the check commands</h3>
      <p>
        These commands will run in <code>{run.project}</code> after each round of every task, as you, <strong>without a sandbox</strong>: they can
        read your files and reach the network like any program you run. You approve them once for this project; a changed command asks again.
        A worker can change what a command does by editing the project's scripts: the results say when a script changed.
      </p>
      <ol className="rn-checks-list">
        {pending.map((p) => (
          <li key={p.hash} className="rn-check-pending" data-check={p.name}>
            <div className="rn-check-name">
              <strong>{p.name}</strong> <span className="rn-none">({p.required ? "required" : "informational"})</span>
            </div>
            <pre className="rn-check-argv" aria-label={`Command of ${p.name}`}>{argvText(p.argv)}</pre>
            <div className="rn-none rn-check-meta">
              Folder: <code>{p.cwd ? p.cwd : "the task's folder"}</code>, time limit {p.timeout} s
              {p.env.length > 0 ? <>, also gets <code>{p.env.join(", ")}</code></> : null}
              {p.files.length > 0 ? <>, runs the project's <code>{p.files.join(", ")}</code></> : null}
            </div>
          </li>
        ))}
      </ol>
      <div className="rn-actions">
        <button type="button" className="primary" disabled={busy} onClick={() => act(() => runsApi.approveChecks(run.id, pending.map((p) => p.hash)))}>
          Approve and start
        </button>
        <button type="button" className="danger" disabled={busy} onClick={() => act(() => runsApi.stop(run.id))}>
          Stop run
        </button>
      </div>
    </section>
  );
}

function statusText(r: CheckResult): string {
  if (r.outcome === "failed" && r.exitCode !== null) return `exit status ${r.exitCode}`;
  if (r.outcome === "signalled" && r.signal !== null) return `signal ${r.signal}`;
  if (r.outcome === "passed") return "exit status 0";
  return r.reason || outcomeWord(r.outcome);
}

/** The checks of the task's last round that ran any. */
export function CheckResults({ task }: { task: Task }) {
  const round = [...task.rounds].reverse().find((r) => (r.checks ?? []).length > 0);
  if (!round) return null;
  const checks = round.checks ?? [];
  const commit = checks[0]?.commit;
  return (
    <details className="rn-check-results" data-task-checks={task.id}>
      <summary>
        Checks run by KAgent, round {round.round}: {checks.filter((c) => c.outcome === "passed").length} of {checks.length} passed
      </summary>
      <p className="rn-none">
        On {commit ? <code>{commit.slice(0, 8)}</code> : "no commit (not a git repository)"}
        {checks[0]?.dirty ? " with uncommitted changes" : ""}. An exit status proves the command's result, not that the tests are honest.
      </p>
      <ul className="rn-checks-list">
        {checks.map((c) => (
          <li key={c.name} className="rn-check-row" data-check={c.name} data-outcome={c.outcome}>
            <div>
              <strong>{c.name}</strong> <span className="rn-check-outcome" data-outcome={c.outcome}>{outcomeWord(c.outcome)}</span>{" "}
              <span className="rn-none">
                ({c.required ? "required" : "informational"}, {statusText(c)}, {c.seconds.toFixed(1)} s)
              </span>
            </div>
            <code className="rn-check-argv-line">{argvText(c.argv)}</code>
            {c.scriptsChanged.length > 0 && <div className="rn-check-changed">The check script {c.scriptsChanged.join(", ")} changed in this task.</div>}
            {(c.head || c.tail) && (
              <details className="rn-check-out">
                <summary>Output{c.truncated ? ` (${c.bytes} bytes, the middle left out)` : ""}</summary>
                <pre>{c.truncated ? `${c.head}\n[...]\n${c.tail}` : `${c.head}${c.tail}`}</pre>
              </details>
            )}
          </li>
        ))}
      </ul>
    </details>
  );
}
