// How the last turn ended, under the last message (api.md section 21): drawn from `meta.lastTurn`, so it is still there after a reload.
// The error is the provider's text: plain text, never Markdown or HTML.
import { useState } from "react";
import type { LastTurn } from "../api";
import { label } from "../picker";
import { retryTurn } from "../store";
import "./turn.css";

/** Asks the model menu of the composer to open. */
export const OPEN_MODEL_MENU = "kagent-open-model-menu";

/** The line of a failed turn: "No answer" only when the turn left no text; over an answer (the model's, or the daemon's account at the
 *  request limit, context.md section 5) it says Stopped and why. */
export function failedLine(error: string | undefined, answered: boolean): string {
  const why = (error || "the model did not answer").slice(0, 300);
  if (!answered) return `No answer: ${why}`;
  const limit = /^stopped after (\d+) model requests \(max iterations\)$/.exec(why);
  return limit ? `Stopped: ${limit[1]} model requests (the limit)` : `Stopped: ${why}`;
}

export default function TurnEnd({ sessionId, last, running, answered }: { sessionId: string; last: LastTurn | null | undefined; running: boolean; answered: boolean }) {
  const [busy, setBusy] = useState(false);
  if (running || !last || (last.status !== "failed" && last.status !== "cancelled")) return null;
  const again = () => {
    setBusy(true);
    retryTurn(sessionId).finally(() => setBusy(false));
  };
  const failed = last.status === "failed";
  return (
    <div className={`turn-end ${failed ? "failed" : "cancelled"}`} role="note" data-testid="turn-end" data-status={last.status}>
      <div className="turn-end-text">
        {failed ? failedLine(last.error, answered) : "Stopped."}
        {failed && last.model && <span className="turn-end-model"> ({label(last.model)})</span>}
      </div>
      <div className="turn-end-actions">
        <button type="button" className="turn-link" disabled={busy} onClick={again}>
          Try again
        </button>
        {failed && (
          <button type="button" className="turn-link" onClick={() => window.dispatchEvent(new CustomEvent(OPEN_MODEL_MENU))}>
            Choose another model
          </button>
        )}
      </div>
    </div>
  );
}
