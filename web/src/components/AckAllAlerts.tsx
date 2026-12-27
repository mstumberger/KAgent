// "Acknowledge all shown" of the Alerts view (alerts.md section 1.1): a question that names the count and lists every high-severity
// alert. The set is the one on the page when the button was pressed: an alert that arrives while the dialog is open is not in it.
import { useState } from "react";
import { api, type Alert } from "../api";
import Dialog from "../settings/dialog";
import "./ack-all-alerts.css";

const plural = (n: number) => `${n} alert${n === 1 ? "" : "s"}`;

/** `24 persist-unit, 3 unit-failed`. */
function byRule(alerts: Alert[]): string {
  const counts = new Map<string, number>();
  for (const a of alerts) counts.set(a.rule, (counts.get(a.rule) ?? 0) + 1);
  return [...counts].map(([rule, n]) => `${n} ${rule}`).join(", ");
}

export default function AckAllAlerts({ shown, onAcked }: { shown: Alert[]; onAcked: (ids: string[]) => void }) {
  const [asked, setAsked] = useState<Alert[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const open = shown.filter((a) => a.status === "open");
  const high = (asked ?? []).filter((a) => a.severity === "high");
  const rest = (asked ?? []).filter((a) => a.severity !== "high");

  const run = async () => {
    if (!asked) return;
    setBusy(true);
    setError("");
    const done: string[] = [];
    try {
      for (const a of asked) {
        await api.post(`/api/alerts/${a.id}/ack`, {});
        done.push(a.id);
      }
      setAsked(null);
    } catch (e) {
      setAsked(asked.filter((a) => !done.includes(a.id)));
      setError(`${done.length} of ${asked.length} acknowledged, then it failed: ${e instanceof Error ? e.message : String(e)}`);
    }
    setBusy(false);
    onAcked(done);
  };

  if (open.length === 0 && !asked) return null;
  return (
    <>
      <button
        type="button"
        data-act="ack-all"
        onClick={() => {
          setError("");
          setAsked(open);
        }}
      >
        Acknowledge all shown ({open.length})
      </button>
      {asked && (
        <Dialog
          title={`Acknowledge ${plural(asked.length)}?`}
          onClose={() => {
            if (!busy) setAsked(null);
          }}
          footer={
            <>
              <button type="button" disabled={busy} onClick={() => setAsked(null)}>
                Cancel
              </button>
              <button type="button" className="primary" disabled={busy} onClick={() => void run()}>
                {busy ? "Acknowledging..." : `Acknowledge ${plural(asked.length)}`}
              </button>
            </>
          }
        >
          <div className="ack-all">
            {high.length > 0 && (
              <>
                <p className="ack-all-high">{high.length} of high severity:</p>
                <ul>
                  {high.map((a) => (
                    <li key={a.id}>
                      {a.title} <span className="rule">{a.rule}</span>
                    </li>
                  ))}
                </ul>
              </>
            )}
            {rest.length > 0 && (
              <p>
                {high.length > 0 ? "And " : ""}
                {plural(rest.length)} of lower severity: {byRule(rest)}.
              </p>
            )}
            <p>They stay in the list under "show acknowledged". Nothing is deleted.</p>
            {error && (
              <p className="ack-all-error" role="alert">
                {error}
              </p>
            )}
          </div>
        </Dialog>
      )}
    </>
  );
}
