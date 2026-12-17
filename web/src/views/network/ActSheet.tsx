// The confirm sheet of the Network view (network-guard.md section 21): what will happen, to whom, until when and how to undo it, in plain
// words, and the daemon's own refusal when a check says no. Nothing changes until the owner presses the one button.
import { useEffect, useState } from "react";
import { ApiError } from "../../api";
import Dialog from "../../settings/dialog";
import { needsPlan, send, words, type Act, type Plan } from "./actions";

type Caps = { entries: number; perMinute: number; perHour: number };

export default function ActSheet({ act, caps, onClose, onDone }: { act: Act; caps?: Caps; onClose: () => void; onDone: (message: string) => void }) {
  const [plan, setPlan] = useState<Plan | null>(null);
  const [why, setWhy] = useState("");
  const [checking, setChecking] = useState(needsPlan(act));
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState("");

  // The daemon runs every check without writing anything, so a refusal shows before the owner confirms.
  useEffect(() => {
    if (!needsPlan(act)) return;
    let alive = true;
    send.plan(act).then(
      (p) => {
        if (!alive) return;
        setPlan(p);
        setChecking(false);
      },
      (e) => {
        if (!alive) return;
        setWhy(e instanceof ApiError ? e.message : String(e));
        setChecking(false);
      },
    );
    return () => {
      alive = false;
    };
  }, [act]);

  const w = words(act, plan, caps);
  const run = async () => {
    setBusy(true);
    setFailed("");
    try {
      onDone(await send.run(act));
    } catch (e) {
      setFailed(e instanceof ApiError ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={w.title}
      onClose={() => {
        if (!busy) onClose();
      }}
      footer={
        <>
          <button onClick={onClose} disabled={busy}>Cancel</button>
          <button className={w.danger ? "danger" : "primary"} data-act="confirm" disabled={busy || checking || !!why} onClick={() => void run()}>
            {busy ? "Working..." : w.confirm}
          </button>
        </>
      }
    >
      <div className="net-sheet" data-sheet={act.kind}>
        <dl>
          {w.lines.map((l) => (
            <div key={l.label}>
              <dt>{l.label}</dt>
              <dd>{l.text}</dd>
            </div>
          ))}
        </dl>
        {checking && <p className="hint" data-state="checking">Checking with the router...</p>}
        {why && <p className="net-state bad" role="alert" data-state="refused"><b>Refused.</b> {why}</p>}
        {w.warn && !why && <p className="net-state warn" data-state="warning">{w.warn}</p>}
        {failed && <p className="net-state bad" role="alert" data-state="failed">{failed}</p>}
      </div>
    </Dialog>
  );
}
