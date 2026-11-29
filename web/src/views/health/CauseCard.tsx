// One cause: its size, count and evidence, and the actions of the three kinds (docs/specs/health.md section 5).
import { useState } from "react";
import { api, ApiError } from "../../api";
import type { Cause, OwnerCmd, ToolAnswer } from "./api";
import { human } from "./api";

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function Command({ cmd }: { cmd: OwnerCmd }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="hc-cmd">
      <pre>
        <code>{cmd.text}</code>
      </pre>
      <div className="hc-cmd-side">
        {cmd.root && <span className="hc-root">needs root</span>}
        <button
          className="hc-copy"
          onClick={() => {
            void copy(cmd.text).then((ok) => {
              setCopied(ok);
              window.setTimeout(() => setCopied(false), 1500);
            });
          }}
        >
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <div className="hint">{cmd.why}</div>
    </div>
  );
}

export default function CauseCard({ cause, onFixed }: { cause: Cause; onFixed: () => void }) {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<ToolAnswer | null>(null);
  const [failure, setFailure] = useState("");

  const fix = async () => {
    setBusy(true);
    setFailure("");
    try {
      // The call asks first: the approval card appears as for any call, and this waits for the answer.
      const r = await api.post<ToolAnswer>("/api/ui/tools/health/call", { input: { action: "fix", id: cause.id } });
      setResult(r);
      onFixed();
    } catch (e) {
      setFailure(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="card hc-card" data-id={cause.id} aria-label={cause.title}>
      <header className="hc-head">
        <h3>{cause.title}</h3>
        <span className="hc-size">{cause.bytes > 0 ? human(cause.bytes) : "no size"}</span>
        <span className="hc-count">{cause.count} found</span>
        <span className={`hc-conf hc-conf-${cause.confidence}`}>confidence {cause.confidence}</span>
      </header>
      <p className="hc-summary">{cause.summary}</p>
      <ul className="hc-evidence">
        {cause.evidence.map((e, i) => (
          <li key={i}>
            <code>{e.command}</code>
            {e.count !== null && <b> {e.count}</b>} <span className="hint">{e.note}</span>
          </li>
        ))}
      </ul>
      {cause.items.length > 0 && (
        <details className="hc-items">
          <summary>{cause.items.length} details</summary>
          <ul>
            {cause.items.map((i, k) => (
              <li key={k}>{i}</li>
            ))}
          </ul>
        </details>
      )}
      {cause.actions.map((a, i) => {
        if (a.kind === "no_root") {
          return (
            <div key={i} className="hc-action hc-noroot">
              <div>
                <b>KAgent can do this after you approve it</b> ({a.reversible ? "Changes can undo it" : "cannot be undone"}): {a.what}
              </div>
              <button className="primary hc-fix" disabled={busy} onClick={() => void fix()}>
                {busy ? "Waiting for your approval..." : "Fix..."}
              </button>
            </div>
          );
        }
        if (a.kind === "owner_command") {
          return (
            <div key={i} className="hc-action hc-owner">
              <b>Run these yourself</b> <span className="hint">(KAgent never runs them)</span>
              {a.commands.map((c) => (
                <Command key={c.text} cmd={c} />
              ))}
            </div>
          );
        }
        return (
          <div key={i} className="hc-action hc-notfix">
            <b>Not fixable here:</b> {a.reason}
          </div>
        );
      })}
      {failure && <div className="hc-error" role="alert">{failure}</div>}
      {result && (
        <pre className="hc-result" data-status={result.status}>
          {result.output}
        </pre>
      )}
    </section>
  );
}
