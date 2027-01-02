// The goal of a conversation above the composer (session-goal.md section 14): its text, state and count, with Pause, Resume and Remove.
// The daemon holds the goal and starts the turns; the strip only shows the conversation's meta and calls the four routes.
import { useState } from "react";
import { api } from "../api";
import { failed } from "../goalCommand";
import type { Goal } from "../sessionApi";
import { useStore } from "../store";
import "./goal.css";

/** The daemon's most turns of one goal (session-goal.md section 3). */
const MOST = 50;
const STATE: Record<Goal["state"], string> = { active: "Working", paused: "Paused", done: "Done", blocked: "Blocked" };

export default function GoalStrip({ sessionId }: { sessionId: string | null }) {
  const goal = useStore().metas[sessionId ?? ""]?.goal;
  const [busy, setBusy] = useState(false);
  if (!sessionId || !goal) return null;
  const path = `/api/sessions/${encodeURIComponent(sessionId)}/goal`;
  const run = (call: Promise<unknown>) => {
    setBusy(true);
    void call.catch(failed).finally(() => setBusy(false));
  };
  const atLimit = goal.turns >= goal.maxTurns;
  // At the limit Resume raises it (session-goal.md section 8): ten more, never above the daemon's most.
  const more = Math.min(MOST, goal.maxTurns + 10);
  return (
    <div className={`goal-strip goal-${goal.state}`} role="status" aria-label="Goal" data-testid="goal-strip">
      <span className="goal-state">{STATE[goal.state]}</span>
      <span className="goal-text" title={goal.text}>
        {goal.text}
        {goal.reason ? <span className="goal-reason"> - {goal.reason}</span> : null}
      </span>
      <span className="goal-count">
        turn {goal.turns} of {goal.maxTurns}
      </span>
      {goal.state === "active" && (
        <button type="button" disabled={busy} onClick={() => run(api.post(`${path}/pause`))}>
          Pause
        </button>
      )}
      {goal.state === "paused" && !atLimit && (
        <button type="button" disabled={busy} onClick={() => run(api.post(`${path}/resume`))}>
          Resume
        </button>
      )}
      {goal.state === "paused" && atLimit && (
        <button type="button" disabled={busy || more === goal.maxTurns} title={more === goal.maxTurns ? `A goal has at most ${MOST} turns. Remove it and set it again to go on.` : `Go on with a limit of ${more} turns.`} onClick={() => run(api.post(`${path}/resume`, { maxTurns: more }))}>
          {more === goal.maxTurns ? "Resume" : `${more - goal.maxTurns} more turns`}
        </button>
      )}
      <button type="button" disabled={busy} onClick={() => run(api.del(path))}>
        Remove
      </button>
    </div>
  );
}
