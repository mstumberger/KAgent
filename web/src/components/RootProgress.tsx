// A running system update or upgrade in the conversation: the phase, the last lines of the
// package manager (text only: they are its words, never markup), and Stop while it is safe.
import { useState } from "react";
import { dismissRootRun, stopRootRun, useRootRun } from "../rootProgress";
import "./root.css";

const PHASE: Record<string, string> = { prepare: "preparing", download: "downloading", install: "installing", done: "finished" };

export default function RootProgress({ sessionId }: { sessionId: string | null }) {
  const run = useRootRun(sessionId);
  const [said, setSaid] = useState("");
  if (!run || !sessionId) return null;
  const done = run.phase === "done";
  const stop = async () => {
    try {
      setSaid(await stopRootRun());
    } catch (e) {
      setSaid(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <div className={`root-progress ${done ? "done" : ""}`} role="status" aria-label="System update progress" data-phase={run.phase}>
      <div className="root-progress-head">
        <span className="root-progress-badge">root</span>
        <span className="root-progress-phase">System packages: {PHASE[run.phase] ?? run.phase}</span>
        {!done && run.stoppable && (
          <button className="danger" onClick={() => void stop()}>
            Stop
          </button>
        )}
        {!done && !run.stoppable && run.phase === "install" && <span className="root-progress-note">installing: cannot be stopped safely</span>}
        {done && (
          <button onClick={() => dismissRootRun(sessionId)} aria-label="Hide the progress">
            Hide
          </button>
        )}
      </div>
      <pre className="root-progress-lines">{run.lines.join("\n")}</pre>
      {said && <div className="root-progress-said">{said}</div>}
    </div>
  );
}
