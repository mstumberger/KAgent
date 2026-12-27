// "Acknowledge all shown" of the Alerts view (alerts.md section 1.1): a question that names the count and lists every alert that
// always asks. The set is the one on the page when the button was pressed: an alert that arrives while the dialog is open is not in it, and
// one that changed is refused by the daemon (409) and shown again as it is now.
import { useState } from "react";
import { api, ApiError, type Alert } from "../api";
import Dialog from "../settings/dialog";
import "./ack-all-alerts.css";

const plural = (n: number) => `${n} alert${n === 1 ? "" : "s"}`;

/** `2 disk-space, 1 thermal`. */
function byRule(alerts: Alert[]): string {
  const counts = new Map<string, number>();
  for (const a of alerts) counts.set(a.rule, (counts.get(a.rule) ?? 0) + 1);
  return [...counts].map(([rule, n]) => `${n} ${rule}`).join(", ");
}

function Titles({ alerts }: { alerts: Alert[] }) {
  return (
    <ul>
      {alerts.map((a) => (
        <li key={a.id}>
          {a.title} <span className="rule">{a.rule}</span>
          {a.count > 1 && ` x${a.count}`}
        </li>
      ))}
    </ul>
  );
}

/** `reload` reads the list of the page again and returns it. */
export default function AckAllAlerts({ shown, onAcked, reload }: { shown: Alert[]; onAcked: (ids: string[]) => void; reload: () => Promise<Alert[]> }) {
  const [asked, setAsked] = useState<Alert[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const open = shown.filter((a) => a.status === "open");
  const high = (asked ?? []).filter((a) => a.severity === "high");
  // An alert of a daemon that does not say it is listed by its title too.
  const asks = (asked ?? []).filter((a) => a.severity !== "high" && a.asks !== false);
  const rest = (asked ?? []).filter((a) => a.severity !== "high" && a.asks === false);

  const run = async () => {
    if (!asked) return;
    setBusy(true);
    setError("");
    const done: string[] = [];
    const changed: string[] = [];
    try {
      for (const a of asked) {
        try {
          await api.post(`/api/alerts/${a.id}/ack`, { severity: a.severity, count: a.count });
          done.push(a.id);
        } catch (e) {
          if (!(e instanceof ApiError && e.status === 409)) throw e;
          changed.push(a.id);
        }
      }
      onAcked(done);
      const again = changed.length > 0 ? (await reload()).filter((a) => a.status === "open" && changed.includes(a.id)) : [];
      setAsked(again.length > 0 ? again : null);
      if (again.length > 0) setError(`${done.length} acknowledged. ${plural(again.length)} changed after the list was shown and ${again.length === 1 ? "is" : "are"} still open: look again.`);
    } catch (e) {
      onAcked(done);
      setAsked(asked.filter((a) => !done.includes(a.id)));
      setError(`${done.length} of ${asked.length} acknowledged, then it failed: ${e instanceof Error ? e.message : String(e)}`);
    }
    setBusy(false);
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
                <Titles alerts={high} />
              </>
            )}
            {asks.length > 0 && (
              <>
                <p className="ack-all-asks">{asks.length} that could be an intruder's work:</p>
                <Titles alerts={asks} />
              </>
            )}
            {rest.length > 0 && (
              <p>
                {high.length + asks.length > 0 ? "And " : ""}
                {plural(rest.length)} about the machine's health: {byRule(rest)}.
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
