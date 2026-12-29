// A pushed task's pull request, watched read only (pr-readiness.md section 8): the verdict, what is in the way, Check now and Stop.
// KAgent reads it with the owner's gh login and never merges. Names that came from GitHub are text, never markup or a link.
import { useEffect, useState } from "react";
import { ago, readinessApi, safeLink, stateWord, type Overview, type Watch } from "./readinessApi";

function Shown({ w, busy, act }: { w: Watch; busy: boolean; act: (f: () => Promise<Watch>) => void }) {
  const link = safeLink(w.link);
  const names = (w.status?.reasons ?? []).flatMap((r) => (r.code === "checksFailing" ? (r.names ?? []) : []));
  const more = (w.status?.reasons ?? []).reduce((n, r) => n + (r.code === "checksFailing" ? (r.more ?? 0) : 0), 0);
  const ended = w.state.kind === "ended";
  return (
    <div className="rn-watch" data-watch-verdict={w.state.kind === "watching" ? (w.status?.verdict ?? "unread") : w.state.kind}>
      <div>
        <span className={`rn-watch-word rn-watch-${w.status?.verdict ?? "unread"}`}>{stateWord(w)}</span>{" "}
        {link ? <a href={link} target="_blank" rel="noreferrer noopener">{w.repo} #{w.number}</a> : <span>{w.repo} #{w.number}</span>}
        {w.headShort && <> <code>{w.headShort}</code></>}
        <span className="rn-none"> {ago(w.checkedAt)}</span>
      </div>
      {!ended && (w.phrases ?? []).length > 0 && <ul className="rn-watch-reasons">{(w.phrases ?? []).map((p, i) => <li key={i}>{p}</li>)}</ul>}
      {!ended && names.length > 0 && <div className="rn-none rn-watch-names">Failing: {names.map((n, i) => <code key={i}>{n}</code>)}{more > 0 && ` and ${more} more`}</div>}
      {(w.notePhrases ?? []).length > 0 && <div className="rn-none">Note: {(w.notePhrases ?? []).join("; ")}</div>}
      {w.lastError && <pre className="rn-watch-error" aria-label="gh's last complaint">{w.lastError}</pre>}
      <div className="row">
        {!ended && <button disabled={busy} onClick={() => act(() => readinessApi.check(w.run, w.task))}>Check now</button>}
        {!ended && <button disabled={busy} onClick={() => act(() => readinessApi.stop(w.run, w.task))}>Stop watching</button>}
      </div>
    </div>
  );
}

/** Inside a pushed task's block: the field to start a watch, or the watch. */
export default function Readiness({ run, task, onError }: { run: string; task: string; onError: (m: string) => void }) {
  const [ov, setOv] = useState<Overview | null>(null);
  const [pr, setPr] = useState("");
  const [busy, setBusy] = useState(false);
  // An unreadable overview shows nothing: the push card itself works without it.
  const load = () => readinessApi.overview().then(setOv, () => {});
  useEffect(() => {
    void load();
  }, [run, task]);
  const mine = ov?.watches.find((w) => w.run === run && w.task === task);
  const act = (f: () => Promise<Watch>) => {
    setBusy(true);
    f().then(
      () => {
        onError("");
        return load();
      },
      (e) => onError(e instanceof Error ? e.message : String(e)),
    ).finally(() => setBusy(false));
  };
  if (!ov) return null;
  if (!ov.enabled && !mine) return <div className="rn-none rn-watch-off">Watching pull requests is off (Settings -&gt; Workflows -&gt; Publishing).</div>;
  const active = mine && mine.state.kind !== "ended";
  return (
    <div className="rn-watch-box" data-readiness={task}>
      {mine && <Shown w={mine} busy={busy} act={act} />}
      {!active && ov.enabled && (
        <form
          className="row"
          onSubmit={(e) => {
            e.preventDefault();
            act(() => readinessApi.watch(run, task, pr.trim()));
          }}
        >
          <input aria-label="Pull request number or link" placeholder="Pull request number or link" value={pr} onChange={(e) => setPr(e.target.value)} />
          <button type="submit" className="primary" disabled={busy || pr.trim() === ""}>{mine ? "Watch again" : "Watch"}</button>
          <span className="rn-none">KAgent reads it with your gh login and never merges.</span>
        </form>
      )}
    </div>
  );
}
