// "Waiting for <model>... <n> s" where the answer will appear, with the latest status line of the turn and, after 20 s, Stop.
// Its own timer and its own store: nothing else renders while the seconds tick (ui-performance.md section 5).
import { useEffect, useLayoutEffect, useState } from "react";
import { countRender } from "../perfCount";
import { label } from "../picker";
import { cancelSession } from "../store";
import { useWaiting } from "../waiting";
import "./turn.css";

/** After this many seconds the line offers Stop. */
export const STOP_AFTER_S = 20;

export default function WaitingLine({ sessionId, onGrow }: { sessionId: string | null; onGrow: (force?: boolean) => void }) {
  const w = useWaiting(sessionId);
  const turnId = w?.turnId;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!turnId) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => {
      clearInterval(timer);
    };
  }, [turnId]);
  const status = w?.status ?? "";
  useLayoutEffect(() => {
    if (turnId) onGrow();
  }, [turnId, status, onGrow]);
  if (!w) return null;
  countRender("WaitingLine");
  const secs = Math.max(0, Math.floor((now - w.since) / 1000));
  return (
    <div className="waiting-line" role="status" data-testid="waiting-line">
      <span className="waiting-text">
        Waiting for {label(w.model) || "the model"}... <span className="waiting-secs">{secs} s</span>
      </span>
      {w.status && <span className="waiting-status">{w.status}</span>}
      {secs >= STOP_AFTER_S && (
        <button type="button" className="turn-link" onClick={() => void cancelSession()}>
          Stop
        </button>
      )}
    </div>
  );
}
