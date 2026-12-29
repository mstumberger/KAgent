// The queue of the tickets the owner moved to todo (factory.md section 12.6): what waits and why, with Pause and Resume.
import { useEffect, useState } from "react";
import { useStore } from "../../store";
import { errorMessage, ticketsApi, type DeskQueueView } from "../../views/Tickets/api";

const STATE: Record<DeskQueueView["items"][number]["state"], string> = { queued: "queued", started: "planning", held: "held" };

export default function DeskQueue() {
  const tick = useStore().ticketsTick;
  const [view, setView] = useState<DeskQueueView | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    ticketsApi.queue().then(
      (v) => {
        if (live) setView(v);
      },
      (e) => {
        if (live) setError(errorMessage(e));
      },
    );
    return () => {
      live = false;
    };
  }, [tick]);
  const turn = async (to: "pause" | "resume") => {
    setBusy(true);
    try {
      setView(await ticketsApi.queueTurn(to));
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="desk-queue" role="group" aria-label="Queue of plans">
      <h4>Queue of plans</h4>
      {view && (
        <>
          <p className="hint" role="status" data-testid="desk-queue-state">
            {view.paused ? `Paused: ${view.why}. Nothing starts until you press Resume.` : "Running: tickets you move to todo are planned one at a time."}
          </p>
          {view.unsaved && <p className="ui-inline-bad" role="alert">The queue is not on disk yet: {view.unsaved}</p>}
          {view.items.length === 0 ? (
            <p className="hint">Nothing waits.</p>
          ) : (
            <ul>
              {view.items.map((i) => (
                <li key={i.key} data-key={i.key}>
                  <strong>{i.key}</strong> {i.title} <span className="hint">({STATE[i.state]}{i.reason ? `: ${i.reason}` : ""})</span>
                </li>
              ))}
            </ul>
          )}
          {view.goes.length > 0 && <p className="hint">Gos that wait for a free run: {view.goes.map((g) => g.key).join(", ")}</p>}
          <div className="row">
            <button type="button" disabled={busy} onClick={() => void turn(view.paused ? "resume" : "pause")}>{view.paused ? "Resume" : "Pause"}</button>
          </div>
        </>
      )}
      {error && <p className="ui-inline-bad" role="alert">{error}</p>}
    </div>
  );
}
