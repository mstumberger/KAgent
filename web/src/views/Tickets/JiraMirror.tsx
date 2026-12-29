// The Jira block of a ticket's pane (tickets.md section 16.8): Mirror to Jira (one issue per ticket), Update in Jira after the difference,
// Refresh that only shows. Each write opens a confirmation that shows exactly what is sent; its Confirm is enabled only once the daemon took
// the "confirmation open" word (the desktop guard, time-tracker.md section 13.7.1). What the confirmation shows is taken when it opens and is
// what Confirm sends: a change of the ticket (or of the target) while it is open closes it, and nothing is sent. Text from Jira is untrusted:
// text nodes only.
import { useCallback, useEffect, useState } from "react";
import { errorMessage, type Ticket } from "./api";
import { marked, mirrorApi, safeUrl, type MirrorPreview, type MirrorView, type RemoteIssue } from "./jiraApi";
import { useConfirmArmed } from "../Time/armed";

type Ask = "create" | "update";

/** One open confirmation: what it showed when it opened, and so what its Confirm sends. */
interface Open {
  ask: Ask;
  /** Its own id (the "confirmation open" word, and the answer of Jira's issue that belongs to it). */
  id: string;
  /** The ticket as it was when it opened. */
  stamp: string;
  preview: MirrorPreview;
  site: string;
  project: string;
  issueType: string;
  /** Jira's issue as read for this Update; null until it came. */
  remote: RemoteIssue | null;
}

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
  const [open, setOpen] = useState<Open | null>(null);
  const [busy, setBusy] = useState(false);
  const [shown, setShown] = useState<RemoteIssue | null>(null);
  const stamp = `${t.key}|${t.updatedAt}|${t.jira?.state ?? ""}|${t.jira?.key ?? ""}|${t.jira?.sentDigest ?? ""}`;
  // The ticket or the target changed since the confirmation opened: it is closed, its Confirm is gone, nothing is sent.
  const stale = open !== null && (!view || open.stamp !== stamp || open.preview.digest !== view.preview.digest || open.site !== view.site
    || open.project !== view.project || open.issueType !== view.issueType);
  const armed = useConfirmArmed(open && !stale ? open.id : null, "mirror");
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
  const ask = open?.ask ?? null;
  const close = () => { setOpen(null); setError(""); };
  const start = (what: Ask): Open => {
    const o: Open = { ask: what, id: `${what}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`, stamp, preview: view.preview, site: view.site,
                      project: view.project, issueType: view.issueType, remote: null };
    setError("");
    setOpen(o);
    return o;
  };
  const openUpdate = () => {
    const o = start("update");
    mirrorApi.remote(t.key).then(
      (r) => { setOpen((cur) => (cur && cur.id === o.id ? { ...cur, remote: r } : cur)); },
      (e) => { setError(errorMessage(e)); },
    );
  };
  const refresh = () => {
    setError("");
    mirrorApi.remote(t.key).then(setShown, (e) => setError(errorMessage(e)));
  };
  const confirm = () => {
    if (!open || stale || !armed) return;
    setBusy(true);
    setError("");
    // What the confirmation showed, never what the pane holds now.
    const sent = open.ask === "create" ? mirrorApi.create(t.key, open.preview.digest, open.site) : mirrorApi.update(t.key, open.preview.digest, open.site, open.remote?.digest ?? "");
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
        {!view.enabled && <span className="hint" data-testid="jira-off">Mirroring to Jira is off: Settings -&gt; Time tracker -&gt; Jira -&gt; Mirror tickets to Jira.</span>}
        {view.enabled && view.why && <span className="hint" data-testid="jira-why">{view.why}</span>}
        {view.enabled && view.canWrite && !key && (
          <button type="button" data-testid="jira-mirror" disabled={busy || open !== null} onClick={() => { start("create"); }}>Mirror to Jira</button>
        )}
        {view.enabled && key && (
          <>
            {view.canWrite && <button type="button" data-testid="jira-update" disabled={busy || open !== null} onClick={openUpdate}>Update in Jira</button>}
            <button type="button" data-testid="jira-refresh" disabled={busy} onClick={refresh}>Refresh</button>
          </>
        )}
      </div>
      {view.enabled && rec?.state === "creating" && <p className="hint" data-testid="jira-unfinished">A mirror did not finish: Confirm looks for its issue first.</p>}
      {shown && (
        <p className="tk-jira-remote" data-testid="jira-remote">
          In Jira: <strong data-testid="jira-remote-status">{shown.status || "no status"}</strong>, <span data-testid="jira-remote-summary">{shown.summary}</span>
          {shown.summary !== t.title && <span className="hint"> (the ticket says: {t.title})</span>}
          {shown.ours === false && <span className="hint" data-testid="jira-not-ours"> This issue does not carry the ticket's label or is of another project: KAgent will not update it.</span>}
        </p>
      )}
      {error && <p className="tk-error" role="alert" data-testid="jira-error">{error}</p>}
      {open && stale && (
        <div className="tk-jira-confirm" role="dialog" aria-label="The ticket changed" data-testid="jira-changed">
          <p>The ticket changed while the confirmation was open: nothing was sent. Look at it again.</p>
          <div className="row">
            <button type="button" data-testid="jira-changed-close" onClick={close}>Close</button>
          </div>
        </div>
      )}
      {open && !stale && (
        <div className="tk-jira-confirm" role="dialog" aria-label={ask === "create" ? "Mirror to Jira" : "Update in Jira"} data-testid="jira-confirm">
          <p>
            <strong>{ask === "create" ? "Mirror to Jira" : `Update ${key ?? ""} in Jira`}</strong>: to <strong data-testid="jira-confirm-site">{open.site}</strong>
            {ask === "create" && <>, project <strong data-testid="jira-confirm-project">{open.project}</strong>, type <strong data-testid="jira-confirm-type">{open.issueType}</strong></>}.
          </p>
          {open.preview.removed && <p className="hint" data-testid="jira-removed">Secrets were taken out of the text.</p>}
          {open.preview.hidden > 0 && <p className="hint" data-testid="jira-hidden">{open.preview.hidden} hidden {open.preview.hidden === 1 ? "character" : "characters"} removed.</p>}
          <p className="hint" data-testid="jira-plain">Sent as plain text: nothing in it becomes a link, a mention or an image in Jira.</p>
          {ask === "create" ? (
            <>
              <span className="tk-by">Summary</span>
              <p className="tk-jira-text" data-testid="jira-confirm-summary">{open.preview.summary}</p>
              <span className="tk-by">Description</span>
              <pre className="tk-jira-text" data-testid="jira-confirm-description">{open.preview.description}</pre>
            </>
          ) : open.remote ? (
            <>
              <p data-testid="jira-diff-summary">
                Summary: {open.remote.summary === open.preview.summary ? "same" : "changes"}
              </p>
              <div className="tk-jira-diff">
                <Side label="In Jira now" lines={[open.remote.summary]} other={[open.preview.summary]} testid="jira-diff-summary-old" />
                <Side label="Will be sent" lines={[open.preview.summary]} other={[open.remote.summary]} testid="jira-diff-summary-new" />
              </div>
              <p data-testid="jira-diff-description">
                Description: {open.remote.description === open.preview.description ? "same" : "changes"}
              </p>
              <div className="tk-jira-diff">
                <Side label="In Jira now" lines={lines(open.remote.description)} other={lines(open.preview.description)} testid="jira-diff-old" />
                <Side label="Will be sent" lines={lines(open.preview.description)} other={lines(open.remote.description)} testid="jira-diff-new" />
              </div>
            </>
          ) : (
            !error && <p className="hint">Reading the issue in Jira...</p>
          )}
          <div className="row">
            <button type="button" className="primary" data-testid="jira-confirm-go" disabled={busy || !armed || (ask === "update" && !open.remote)} onClick={confirm}>
              {busy ? "Sending..." : armed ? (ask === "create" ? "Confirm: mirror to Jira" : "Confirm: update in Jira") : "Waiting for KAgent..."}
            </button>
            <button type="button" data-testid="jira-confirm-cancel" disabled={busy} onClick={close}>Cancel</button>
          </div>
        </div>
      )}
    </section>
  );
}
