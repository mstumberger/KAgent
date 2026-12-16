// The project's checks that KAgent runs itself (workflows.md section 16): the card that asks the owner to approve the exact commands
// of a waiting run, and the results of a task's last round with checks. Output was printed by the project's code: shown as text only
// (React escapes it), collapsed.
import { useState } from "react";
import { errorMessage, runsApi, type CheckOutcome, type CheckResult, type CheckTerms, type Run, type Task } from "./api";

const OUTCOME: Record<CheckOutcome, string> = {
  passed: "passed",
  failed: "failed",
  timed_out: "timed out",
  signalled: "killed by a signal",
  cancelled: "cancelled",
  refused: "refused",
  not_approved: "not approved",
  no_sandbox: "not run: no sandbox",
  no_gate: "no gate",
  error: "could not start",
};

export const outcomeWord = (o: CheckOutcome) => OUTCOME[o];

/** One argument per entry, as it will be passed: quoted so a space or an empty word is visible. */
export function argvText(argv: string[]): string {
  return argv.map((a) => (/^[A-Za-z0-9_./=:,+@%-]+$/.test(a) ? a : `'${a.replace(/'/g, "'\\''")}'`)).join(" ");
}

/** How a pending command will run (section 23.5), in words. */
export function termsText(t: CheckTerms | undefined): string {
  if (!t || t.mode === "unsandboxed") return "without a sandbox, as you: it can read your files and reach the network";
  const net = t.network ? "with network" : "without network";
  const grants = t.grants ?? [];
  return `in a sandbox ${net}${grants.length > 0 ? `, reading ${grants.join(", ")}` : ", no folder of yours granted"}`;
}

/** How a check ran (section 23.7): the daemon's words. */
export function ranText(r: CheckResult): string {
  if (r.outcome === "no_sandbox") return "did not run: no sandbox";
  if (r.outcome === "no_gate") return "did not run: the project has no gate";
  if (r.outcome === "not_approved" || r.outcome === "refused") return "did not run";
  if (r.sandbox) return r.sandbox.network ? "ran in a sandbox with network" : "ran in a sandbox without network";
  return "ran unsandboxed as the owner";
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
        These commands will run in <code>{run.project}</code> after each round of every task, as you, each as it says below. You approve them
        once for this project; a changed command, or a change of the project's sandbox, mode, folders or network, asks again. A worker can
        change what a command does by editing the project's scripts: the results say when a script changed.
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
            <div className="rn-check-terms" data-terms={p.terms?.mode ?? "unsandboxed"}>
              Runs {p.terms?.mode === "sandboxed" ? termsText(p.terms) : <strong>{termsText(p.terms)}</strong>}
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

/** Which toolchain folder a sandboxed check failed to write (workflows.md section 23.9): it is only ever read in the sandbox. */
export function readOnlyTool(r: CheckResult): "cargo" | "npm" | null {
  if (!r.sandbox || r.outcome === "passed") return null;
  const out = `${r.head}\n${r.tail}`;
  if (!/read-only file system|EROFS/i.test(out)) return null;
  if (/\/\.cargo\/|\/\.rustup\//.test(out)) return "cargo";
  if (/\/\.npm\/|_cacache/.test(out)) return "npm";
  return null;
}

const GRANT_HINT = {
  cargo:
    "It failed writing ~/.cargo, which the sandbox only lets it read. Add ~/.cargo and ~/.rustup to this project's folders on Settings -> Workflows -> Sandbox, and run cargo fetch once outside so the crates are there; a download inside still fails (or set CARGO_HOME to a folder in the worktree among the check's variables).",
  npm: "It failed writing ~/.npm, which the sandbox only lets it read. Add ~/.npm to this project's folders on Settings -> Workflows -> Sandbox and install once outside (npm ci), or set npm_config_cache=/tmp/npm-cache among the check's variables.",
};

function grantHint(r: CheckResult) {
  const tool = readOnlyTool(r);
  return tool && (
    <div className="hint rn-check-grant-hint" data-tool={tool}>
      {GRANT_HINT[tool]}
    </div>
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
        Checks run by KAgent, round {round.round}:{" "}
        {checks.every((c) => c.outcome === "no_gate")
          ? "no gate"
          : `${checks.filter((c) => c.outcome === "passed").length} of ${checks.filter((c) => c.outcome !== "no_gate").length} passed${checks.some((c) => c.outcome === "no_gate") ? ", no gate" : ""}`}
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
            <div className="rn-check-ran" data-ran={c.sandbox ? (c.sandbox.network ? "net" : "sandbox") : "owner"}>
              {ranText(c)}
              {c.sandbox && c.sandbox.grants.length > 0 ? `, reading ${c.sandbox.grants.join(", ")}` : ""}
              {c.sandbox ? ` (${c.sandbox.tool})` : ""}
            </div>
            <code className="rn-check-argv-line">{argvText(c.argv)}</code>
            {grantHint(c)}
            {c.scriptsChanged.length > 0 && <div className="rn-check-changed">The check script {c.scriptsChanged.join(", ")} changed in this task.</div>}
            {(c.lines ?? []).length > 0 && (
              <ul className="rn-check-lines" aria-label="The gate, one line per step">
                {(c.lines ?? []).map((l) => (
                  <li key={l}>
                    <code>{l.replace(/^\[gate\] /, "")}</code>
                  </li>
                ))}
              </ul>
            )}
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
