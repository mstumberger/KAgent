// The stack of branches of a run (workflows.md section 13.9): order, base, commits and what the worker said it checked. Everything a
// worker wrote is shown as text (React escapes it); the commands are printed for the owner to copy, nothing here runs them.
import { useState } from "react";
import { errorMessage, runsApi, type Conflicts, type Run, type StackEntry } from "./api";
import { MergeCheck, RowConflicts } from "./Conflicts";

const short = (sha: string) => sha.slice(0, 8);

function commands(e: StackEntry): string {
  return `git push -u origin ${e.branch}\ngh pr create --base ${e.baseBranch} --head ${e.branch}`;
}

function Entry({ e, conflicts }: { e: StackEntry; conflicts?: Conflicts | null }) {
  return (
    <li className="rn-stack-item" data-task={e.task} data-order={e.order}>
      <div className="rn-stack-head">
        <span className="rn-stack-n">{e.order}.</span> <span className="rn-id">{e.task}</span> <span className="rn-stack-title">{e.title}</span>
        <span className="rn-none"> ({e.state}{e.worktreeState === "removed" ? ", worktree removed" : ""})</span>
      </div>
      <div className="rn-stack-line">
        <code className="rn-stack-branch">{e.branch}</code> on <code className="rn-stack-base">{e.baseBranch}</code> at <code>{short(e.baseSha)}</code>, {e.commitCount} commit{e.commitCount === 1 ? "" : "s"}
      </div>
      <RowConflicts conflicts={conflicts} task={e.task} />
      {e.alsoDepends.length > 0 && <div className="rn-none">Also depends on {e.alsoDepends.join(", ")}: not in this branch, merge them first.</div>}
      {e.commits.length > 0 && (
        <ul className="rn-stack-commits" aria-label={`Commits of ${e.task}`}>
          {e.commits.map((c) => (
            <li key={c.sha}><code>{short(c.sha)}</code> {c.subject}</li>
          ))}
        </ul>
      )}
      <div className="rn-stack-engine" data-engine-checks={e.task}>
        {e.engineChecks ? (
          <>
            <span className="rn-none">Checks run by KAgent on <code>{short(e.engineChecks.commit)}</code>:</span> {e.engineChecks.passed} of {e.engineChecks.run} passed
            {e.engineChecks.lines.filter((l) => l.outcome !== "passed").length > 0 && <span> (not passed: {e.engineChecks.lines.filter((l) => l.outcome !== "passed").map((l) => `${l.name}${l.required ? "" : ", informational"}`).join("; ")})</span>}
            {[...new Set(e.engineChecks.lines.map((l) => l.ran ?? "").filter(Boolean))].length > 0 && (
              <span className="rn-stack-ran">; {[...new Set(e.engineChecks.lines.map((l) => l.ran ?? "").filter(Boolean))].join(", ")}</span>
            )}
          </>
        ) : (
          <span className="rn-none">Checks run by KAgent: none</span>
        )}
      </div>
      <div className="rn-stack-checks">
        <span className="rn-none">Checks, as the worker reported them:</span> <span className="rn-stack-verified">{e.verified || "not stated"}</span>
        {e.notVerified && <div className="rn-none">Not verified: <span className="rn-stack-notverified">{e.notVerified}</span></div>}
      </div>
      <pre className="rn-stack-cmds" aria-label={`Commands for ${e.task}`}>{commands(e)}</pre>
    </li>
  );
}

export default function Stack({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const stack = run.stack ?? [];
  if (stack.length === 0) return null;
  const ended = run.state === "done" || run.state === "failed" || run.state === "stopped";
  const clean = () => {
    setBusy(true);
    runsApi.cleanup(run.id).then(
      (r) => {
        setNote(`${r.removed.length} removed${r.kept.length ? `; kept: ${r.kept.map((k) => `${k.task} (${k.why})`).join("; ")}` : ""}`);
        onError("");
        return runsApi.get(run.id).then(onChanged);
      },
      (e) => onError(errorMessage(e)),
    ).finally(() => setBusy(false));
  };
  return (
    <section className="rn-stack" aria-label="Stack of branches">
      <h3>Stack: merge in this order</h3>
      <p className="rn-none">KAgent never pushes, merges or deletes a branch. The commands are for you to run.</p>
      {run.base && (
        <p className="rn-none">Base: <code>{run.base.branch}</code> at <code>{short(run.base.sha)}</code>{run.base.dirty ? ". The project had uncommitted changes: the tasks started without them." : ""}</p>
      )}
      <ol className="rn-stack-list">
        {stack.map((e) => (
          <Entry key={e.task} e={e} conflicts={run.conflicts} />
        ))}
      </ol>
      <MergeCheck conflicts={run.conflicts} />
      <div className="rn-actions">
        <button type="button" disabled={busy || !ended || stack.every((e) => e.worktreeState === "removed")} title={ended ? "Removes a worktree only when its tree is clean and its branch holds all its commits" : "Only when the run has ended"} onClick={clean}>Remove finished worktrees</button>
      </div>
      {note && <p className="rn-none rn-stack-note" role="status">{note}</p>}
    </section>
  );
}
