// The Jira block of a ticket's pane (tickets.md section 16.8): Mirror to Jira (one issue per ticket), Update in Jira after the difference,
// Refresh that only shows. Each write opens a confirmation that shows exactly what is sent; its Confirm is enabled only once the daemon took
// the "confirmation open" word (the desktop guard, time-tracker.md section 13.7.1). Text from Jira is untrusted: text nodes only.
import { useCallback, useEffect, useState } from "react";
import { errorMessage, type Ticket } from "./api";
import { marked, mirrorApi, safeUrl, type MirrorView, type RemoteIssue } from "./jiraApi";
import { useConfirmArmed } from "../Time/armed";

type Ask = "create" | "update" | null;

function Side({ label, lines, other, testid }: { label: string; lines: string[]; other: string[]; testid: string }) {
  return (
    <div className="tk-jira-side" data-testid={testid}>
      <span className="tk-by">{label}</span>
      <pre>
        {marked(lines, other).map((l, i) => (
          <span key={i} className={l.same ? "" : "tk-jira-changed"} data-changed={l.same ? undefined : "1"}>
            {l.text}
            {"\n"}
          </span>
        ))}
      </pre>
    </div>
  );
}

export default function JiraMirror({ ticket: t }: { ticket: Ticket }) {
  const [view, setView] = useState<MirrorView | null>(null);
  const [error, setError] = useState("");
  const [ask, setAsk] = useState<Ask>(null);
  const [busy, setBusy] = useState(false);
  const [remote, setRemote] = useState<RemoteIssue | null>(null);
  const [shown, setShown] = useState<RemoteIssue | null>(null);
  const armed = useConfirmArmed(ask !== null, "mirror");
  const stamp = `${t.key}|${t.updatedAt}|${t.jira?.state ?? ""}|${t.jira?.key ?? ""}|${t.jira?.sentDigest ?? ""}`;
  const load = useCallback(() => {
    mirrorApi.view(t.key).then((v) => { setView(v); }, (e) => { setError(errorMessage(e)); });
  }, [t.key]);
  useEffect(() => {
    load();
  }, [load, stamp]);
  if (!view) return error ? <div className="tk-jira" data-testid="tk-jira"><p className="tk-error" role="alert">{error}</p></div> : null;
  const rec = view.jira;
  const key = rec?.state === "mirrored" ? rec.key : undefined;
  const url = safeUrl(rec?.url);
  const close = () => { setAsk(null); setRemote(null); setError(""); };
  const openUpdate = () => {
    setError("");
    setRemote(null);
    setAsk("update");
    mirrorApi.remote(t.key).then(setRemote, (e) => setError(errorMessage(e)));
  };
  const refresh = () => {
    setError("");
    mirrorApi.remote(t.key).then(setShown, (e) => setError(errorMessage(e)));
  };
  const confirm = () => {
    if (!ask) return;
    setBusy(true);
    setError("");
    const p = view.preview;
    const sent = ask === "create" ? mirrorApi.create(t.key, p.digest, view.site) : mirrorApi.update(t.key, p.digest, view.site, remote?.digest ?? "");
    sent.then(
      () => { setBusy(false); close(); load(); },
      (e) => { setBusy(false); setError(errorMessage(e)); },
    );
  };
  const lines = (s: string) => s.split("\n");
  return (
    <section className="tk-jira" data-testid="tk-jira" aria-label="Jira">
      <div className="tk-jira-head">
        <span className="tk-jira-title">Jira</span>
        {key && (url ? (
          <a data-testid="jira-key" href={url} target="_blank" rel="noopener noreferrer">{key}</a>
        ) : (
          <code data-testid="jira-key">{key}</code>
        ))}
        {!view.enabled && <span className="hint" data-testid="jira-off">Mirroring to Jira is off: Settings -&gt; Time tracker -&gt; Mirror tickets to Jira.</span>}
        {view.enabled && view.why && <span className="hint" data-testid="jira-why">{view.why}</span>}
        {view.enabled && view.canWrite && !key && (
          <button type="button" data-testid="jira-mirror" disabled={busy || ask !== null} onClick={() => { setError(""); setAsk("create"); }}>Mirror to Jira</button>
        )}
        {view.enabled && key && (
          <>
            {view.canWrite && <button type="button" data-testid="jira-update" disabled={busy || ask !== null} onClick={openUpdate}>Update in Jira</button>}
            <button type="button" data-testid="jira-refresh" disabled={busy} onClick={refresh}>Refresh</button>
          </>
        )}
      </div>
      {view.enabled && rec?.state === "creating" && <p className="hint" data-testid="jira-unfinished">A mirror did not finish: Confirm looks for its issue first.</p>}
      {shown && (
        <p className="tk-jira-remote" data-testid="jira-remote">
          In Jira: <strong data-testid="jira-remote-status">{shown.status || "no status"}</strong>, <span data-testid="jira-remote-summary">{shown.summary}</span>
          {shown.summary !== t.title && <span className="hint"> (the ticket says: {t.title})</span>}
        </p>
      )}
      {error && <p className="tk-error" role="alert" data-testid="jira-error">{error}</p>}
      {ask && (
        <div className="tk-jira-confirm" role="dialog" aria-label={ask === "create" ? "Mirror to Jira" : "Update in Jira"} data-testid="jira-confirm">
          <p>
            <strong>{ask === "create" ? "Mirror to Jira" : `Update ${key ?? ""} in Jira`}</strong>: to <strong data-testid="jira-confirm-site">{view.site}</strong>
            {ask === "create" && <>, project <strong data-testid="jira-confirm-project">{view.project}</strong>, type <strong data-testid="jira-confirm-type">{view.issueType}</strong></>}.
          </p>
          {view.preview.removed && <p className="hint" data-testid="jira-removed">Secrets were taken out of the text.</p>}
          {ask === "create" ? (
            <>
              <span className="tk-by">Summary</span>
              <p className="tk-jira-text" data-testid="jira-confirm-summary">{view.preview.summary}</p>
              <span className="tk-by">Description</span>
              <pre className="tk-jira-text" data-testid="jira-confirm-description">{view.preview.description}</pre>
            </>
          ) : remote ? (
            <>
              <p data-testid="jira-diff-summary">
                Summary: {remote.summary === view.preview.summary ? "same" : "changes"}
              </p>
              <div className="tk-jira-diff">
                <Side label="In Jira now" lines={[remote.summary]} other={[view.preview.summary]} testid="jira-diff-summary-old" />
                <Side label="Will be sent" lines={[view.preview.summary]} other={[remote.summary]} testid="jira-diff-summary-new" />
              </div>
              <p data-testid="jira-diff-description">
                Description: {remote.description === view.preview.description ? "same" : "changes"}
              </p>
              <div className="tk-jira-diff">
                <Side label="In Jira now" lines={lines(remote.description)} other={lines(view.preview.description)} testid="jira-diff-old" />
                <Side label="Will be sent" lines={lines(view.preview.description)} other={lines(remote.description)} testid="jira-diff-new" />
              </div>
            </>
          ) : (
            !error && <p className="hint">Reading the issue in Jira...</p>
          )}
          <div className="row">
            <button type="button" className="primary" data-testid="jira-confirm-go" disabled={busy || !armed || (ask === "update" && !remote)} onClick={confirm}>
              {busy ? "Sending..." : armed ? (ask === "create" ? "Confirm: mirror to Jira" : "Confirm: update in Jira") : "Waiting for KAgent..."}
            </button>
            <button type="button" data-testid="jira-confirm-cancel" disabled={busy} onClick={close}>Cancel</button>
          </div>
        </div>
      )}
    </section>
  );
}
