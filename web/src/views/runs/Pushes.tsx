// The push step's cards (workflows.md section 30.8): each push asks the owner with what it would do, and goes only on his answer to
// those values. Commit subjects are shown as text.
import { useState } from "react";
import { errorMessage, runsApi, type Run } from "./api";
import { pushApi, type PushEntry } from "./pushApi";

const short = (sha?: string) => (sha ?? "").slice(0, 8);
const WORDS: Record<PushEntry["state"], string> = { asking: "asks you", pushed: "pushed", denied: "not pushed: you said no", failed: "not pushed", refused: "refused" };

function Card({ run, e, onError, onChanged }: { run: Run; e: PushEntry; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  const f = e.facts;
  const answer = (approve: boolean) => {
    setBusy(true);
    pushApi.answer(run.id, e.task, e.fingerprint, approve).then(
      (r) => {
        onError("");
        onChanged(r);
      },
      // A 409 renewed the card (the push changed, or pushing is off): read the run again so the new values show.
      (err) => {
        onError(errorMessage(err));
        return runsApi.get(run.id).then(onChanged);
      },
    ).finally(() => setBusy(false));
  };
  return (
    <li className="rn-push" data-push={e.task} data-state={e.state}>
      <div className="rn-stack-head">
        <span className="rn-id">{e.task}</span> <span className={`rn-push-state rn-push-${e.state}`}>{WORDS[e.state]}</span>
        {e.reason && e.state !== "pushed" && <span className="rn-none"> ({e.reason})</span>}
      </div>
      {f && (
        <>
          <div className="rn-stack-line">
            {e.state === "pushed" ? "Pushed" : "Push"} <code>{short(f.sha)}</code> to <code className="rn-push-branch">{f.branch}</code> on <span className="rn-push-remote">{f.remote}</span> (<code className="rn-push-url">{f.host}/{f.path.replace(/^\/+/, "")}</code>)
          </div>
          <div className="rn-none rn-push-replaces">{f.previous ? <>Replaces <code>{short(f.previous)}</code> with <code>{short(f.sha)}</code> (KAgent pushed the first one)</> : "A new branch on the remote"}: {f.commitCount} commit{f.commitCount === 1 ? "" : "s"}, {f.files} file{f.files === 1 ? "" : "s"} changed</div>
          {f.commits.length > 0 && (
            <ul className="rn-stack-commits" aria-label={`Commits to push for ${e.task}`}>
              {f.commits.map((c) => (
                <li key={c.sha}><code>{short(c.sha)}</code> {c.subject}</li>
              ))}
            </ul>
          )}
        </>
      )}
      {(e.state === "asking" || e.state === "failed") && f && (
        <div className="row">
          <button className="primary" disabled={busy} onClick={() => answer(true)}>Push</button>
          <button disabled={busy} onClick={() => answer(false)}>Don't push</button>
        </div>
      )}
    </li>
  );
}

export default function Pushes({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const pushes = run.pushes ?? [];
  if (pushes.length === 0) return null;
  return (
    <section className="rn-pushes" aria-label="Pushes">
      <h3>Push</h3>
      <p className="rn-none">Each push asks you, with exactly what it sends. KAgent never pushes to a protected or default branch, never force pushes over someone else's work, and never merges.</p>
      <ul className="rn-stack-list">
        {pushes.map((e) => (
          <Card key={e.task} run={run} e={e} onError={onError} onChanged={onChanged} />
        ))}
      </ul>
    </section>
  );
}
