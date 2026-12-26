// The push step's cards (workflows.md section 30.8): each push asks the owner with what it would do, and goes only on his answer to
// those values. Commit subjects are shown as text.
import { useState } from "react";
import { errorMessage, runsApi, type Run } from "./api";
import { pushApi, stale, type PullEntry, type PushEntry } from "./pushApi";
import Readiness from "./Readiness";

const short = (sha?: string) => (sha ?? "").slice(0, 8);
const WORDS: Record<PushEntry["state"], string> = { asking: "asks you", pushed: "pushed", denied: "not pushed: you said no", failed: "not pushed", refused: "refused" };

const PULL_WORDS: Record<PullEntry["state"], string> = { asking: "asks you", opened: "opened", denied: "not opened: you said no", failed: "not opened", no_forge: "no forge is set up", refused: "refused" };

/** A value for a POSIX shell, as the daemon prints it: in single quotes, a quote inside written '\''. */
const quoted = (s: string) => `'${s.replace(/'/g, "'\\''")}'`;

/** At most `max` characters; the whole value is in the title. */
const cut = (s: string, max: number) => (s.length > max ? `${s.slice(0, max)}...` : s);

/** The pull request of a pushed branch: KAgent never merges. The forge's link is a link only when it is https. */
function Pull({ p, busy, onAnswer }: { p: PullEntry; busy: boolean; onAnswer: (approve: boolean) => void }) {
  const safe = p.url && p.url.startsWith("https://") ? p.url : null;
  return (
    <div className="rn-pull" data-pull-state={p.state}>
      <div>
        Pull request <code>{p.request.head}</code> into <code>{p.request.base}</code>: <span className="rn-push-state">{PULL_WORDS[p.state]}</span>
        {p.number !== undefined && <> #{p.number}</>}
        {safe ? <> <a href={safe} target="_blank" rel="noreferrer noopener">{safe}</a></> : p.url ? <> <code>{p.url}</code></> : null}
      </div>
      <div className="rn-pull-title">{p.request.title}</div>
      {/* The whole body that is sent (the approval covers it), as text. */}
      <pre className="rn-pull-body" aria-label="The pull request's text">{p.request.body}</pre>
      {p.state === "no_forge" && <pre className="rn-stack-cmds">{`gh pr create --base ${quoted(p.request.base)} --head ${quoted(p.request.head)}`}</pre>}
      {p.reason && p.state !== "no_forge" && <div className="rn-none">{p.reason}</div>}
      {(p.state === "asking" || p.state === "failed") && (
        <div className="row">
          <button className="primary" disabled={busy} onClick={() => onAnswer(true)}>Open pull request</button>
          <button disabled={busy} onClick={() => onAnswer(false)}>Don't open</button>
        </div>
      )}
    </div>
  );
}

function Card({ run, e, onError, onChanged }: { run: Run; e: PushEntry; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [busy, setBusy] = useState(false);
  const f = e.facts;
  const old = stale(e);
  const reopen = () => {
    setBusy(true);
    pushApi.reopen(run.id, e.task).then((r) => { onError(""); onChanged(r); }, (err) => onError(errorMessage(err))).finally(() => setBusy(false));
  };
  const answer = (approve: boolean, pull = false) => {
    setBusy(true);
    (pull ? pushApi.answerPull(run.id, e.task, e.pullRequest?.fingerprint ?? "", approve) : pushApi.answer(run.id, e.task, e.fingerprint, approve)).then(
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
            {e.state === "pushed" ? "Pushed" : "Push"} <code>{short(f.sha)}</code> to <code className="rn-push-branch">{f.branch}</code> on <span className="rn-push-remote">{f.remote}</span> (<code className="rn-push-url" title={`${f.host}/${f.path.replace(/^\/+/, "")}`}>{cut(`${f.host}/${f.path.replace(/^\/+/, "")}`, 120)}</code>)
          </div>
          {e.addressNote && <div className={`rn-push-note${e.addressNote.startsWith("the address differs") ? " rn-push-note-warn" : ""}`}>{e.addressNote}</div>}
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
      {e.pullRequest && <Pull p={e.pullRequest} busy={busy} onAnswer={(approve) => answer(approve, true)} />}
      {/* Watching the pull request the owner opened by hand (pr-readiness.md): read only, only for a pushed task. */}
      {e.state === "pushed" && <Readiness run={run.id} task={e.task} onError={onError} />}
      {(e.state === "asking" || e.state === "failed") && f && (
        <div className="row">
          {/* A failed card older than a day no longer guards KAgent's window, so its Push waits until it is reopened. */}
          {old && <button onClick={reopen} disabled={busy}>Reopen</button>}
          <button className="primary" disabled={busy || old} title={old ? "This failed push is older than a day: reopen it first" : undefined} onClick={() => answer(true)}>Push</button>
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
