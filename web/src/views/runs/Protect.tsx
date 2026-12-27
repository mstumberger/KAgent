// The protected paths of a run (workflows.md section 31.5): the patterns no worker may change, who gave each one, and a field to add
// another while the run goes. There is no control that removes one: a protection holds until the run ends.
import { useState, type FormEvent } from "react";
import { errorMessage, runsApi, type Run } from "./api";
import { when } from "./model";

const ENDED = ["done", "failed", "stopped"];

export function ProtectCard({ run, onError, onChanged }: { run: Run; onError: (m: string) => void; onChanged: (r: Run) => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const list = run.protected ?? [];
  const ended = ENDED.includes(run.state);
  if (ended && list.length === 0) return null;
  const pattern = text.trim();
  const add = (e: FormEvent) => {
    e.preventDefault();
    if (busy || !pattern) return;
    setBusy(true);
    runsApi.protect(run.id, [pattern]).then(
      (r) => {
        setText("");
        onError("");
        onChanged(r);
      },
      (err) => onError(errorMessage(err)),
    ).finally(() => setBusy(false));
  };
  return (
    <section className="rn-pins rn-protect" data-testid="run-protect" aria-labelledby="rn-protect-title">
      <h3 id="rn-protect-title">Protected paths</h3>
      {list.length === 0 ? (
        <p className="rn-none">No path of this run is protected.</p>
      ) : (
        <ul>
          {list.map((p) => (
            <li key={p.pattern} data-protected={p.pattern}>
              <code>{p.pattern}</code> <span className="rn-none">{p.by === "owner" ? "added by you" : "from the workflow"}, {when(p.at)}</span>
            </li>
          ))}
        </ul>
      )}
      {!ended && (
        <form className="rn-protect-add" onSubmit={add}>
          <input value={text} aria-label="Protect another path" placeholder="scripts/gate.sh or tests/**" onChange={(e) => setText(e.target.value)} />
          <button type="submit" disabled={busy || !pattern}>Protect</button>
        </form>
      )}
      <p className="hint">No worker of this run may change these. A round that changes one is not accepted, and no check runs on it. Protections can be added while the run goes. They are never removed from a run.</p>
      <details>
        <summary>What this does not protect</summary>
        <ul>
          <li>A file outside the task&apos;s folder.</li>
          <li>A file a check reads that is not listed here.</li>
          <li>A folder a build writes into: protect files, not build folders, or every build is a violation.</li>
          <li>Your own change to a protected file while a task works in the same folder is blamed on the task.</li>
        </ul>
      </details>
    </section>
  );
}
