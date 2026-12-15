// The desk of a ticket (factory.md sections 5.4 to 5.9): the plan Claude Code wrote, as markdown, and the owner's Plan, Go, Ask for
// changes and Drop. Go sends the hash of the plan this page shows: a plan or a ticket changed since is refused as stale.
import { useEffect, useState } from "react";
import Markdown from "../../components/Markdown";
import { openSession } from "../../store";
import Select from "../../settings/Select";
import { errorMessage, ticketsApi, type DeskBuild, type DeskView, type Ticket } from "./api";

const PHASE: Record<DeskView["phase"], string> = {
  waiting: "Waiting",
  planning: "Planning",
  planned: "Plan ready",
  failed: "No plan",
  building: "Building",
  dropped: "Dropped",
};

/** Shown for a ticket of kind project, self or machine; `stamp` changes when the ticket does, so the block is read again. */
export default function Desk({ ticket }: { ticket: Ticket }) {
  const key = ticket.key;
  const [data, setData] = useState<{ key: string; view: DeskView } | null>(null);
  const [error, setError] = useState("");
  const [asking, setAsking] = useState(false);
  const [words, setWords] = useState("");
  const [dropping, setDropping] = useState(false);
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  // The owner's choice beside Go (factory.md section 7.1): preset from desk.build, sent with the go.
  const [build, setBuild] = useState<DeskBuild | "">("");
  const work = ticket.kind === "project" || ticket.kind === "self" || ticket.kind === "machine";
  useEffect(() => {
    if (!work) return;
    let live = true;
    ticketsApi.desk(key).then(
      (view) => {
        if (live) setData({ key, view });
      },
      (e) => {
        if (live) setError(errorMessage(e));
      },
    );
    return () => {
      live = false;
    };
  }, [key, ticket.updatedAt, work, reload]);
  if (!work) return null;
  const v = data && data.key === key ? data.view : null;
  const act = async (fn: () => Promise<DeskView>) => {
    setBusy(true);
    try {
      const view = await fn();
      setData({ key, view });
      setError("");
      setAsking(false);
      setWords("");
      setDropping(false);
    } catch (e) {
      setError(errorMessage(e));
      setReload((n) => n + 1);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="tk-field tk-desk" aria-label="Plan" data-phase={v?.phase ?? ""}>
      <span>Plan</span>
      {v ? (
        <>
          <div className="tk-desk-head">
            <span className={`tk-phase ph-${v.phase}`}>{PHASE[v.phase]}</span>
            {v.round > 0 && <span className="tk-by">round {v.round}</span>}
            {v.security && <span className="tk-sec" title={v.securityPaths.join(", ")}>security</span>}
            {v.planRun && (
              <button type="button" className="tk-linkbtn tk-desk-link" onClick={() => void openSession(v.planRun ?? "")}>plan run</button>
            )}
            {v.buildRun && <a className="tk-desk-link" href={`/runs/${encodeURIComponent(v.buildRun)}`}>build run</a>}
          </div>
          {v.reason && <p className="tk-desk-reason">{v.reason}</p>}
          {v.planBlocked && v.planBlocked !== v.reason && <p className="tk-desk-reason">{v.planBlocked}</p>}
          {v.security && v.phase === "planned" && <p className="tk-desk-reason">This plan touches the safety of the system ({v.securityPaths.join(", ") || "the label security"}): only your click here starts it.</p>}
          {v.stale && <p className="tk-desk-reason" role="status">The ticket changed after this plan was made: plan again before Go.</p>}
          {v.phase === "waiting" && !v.reason && !v.autoPlan && <p className="tk-desk-reason">Planning waits for your click (desk.autoPlan is off).</p>}
          {v.plan && (
            <div className="tk-plan" aria-label="The plan">
              <Markdown text={v.plan} />
            </div>
          )}
          {error && <div className="tk-error" role="alert">{error}</div>}
          <div className="tk-desk-actions">
            {v.canPlan && (v.phase !== "planned" || v.stale) && (
              <button type="button" disabled={busy} onClick={() => void act(() => ticketsApi.deskPlan(key))}>Plan</button>
            )}
            {v.phase === "planned" && (
              <div className="tk-desk-build">
                <span>Build</span>
                <Select aria-label="Who builds it" value={build || v.build || "single"} onChange={(e) => setBuild(e.target.value as DeskBuild)}>
                  <option value="single">Claude Code alone</option>
                  <option value="team">the team ({v.teamWorkflow || "team-ticket"})</option>
                </Select>
              </div>
            )}
            {v.phase === "planned" && (
              <button type="button" className="primary" disabled={busy || !v.canGo || !v.planHash} onClick={() => void act(() => ticketsApi.deskGo(key, v.planHash ?? "", build || v.build || "single"))}>Go</button>
            )}
            {v.phase === "planned" && !asking && (
              <button type="button" disabled={busy} onClick={() => setAsking(true)}>Ask for changes</button>
            )}
            {v.phase !== "dropped" && v.phase !== "building" &&
              (dropping ? (
                <>
                  <span>Drop {key}?</span>
                  <button type="button" className="danger" disabled={busy} onClick={() => void act(() => ticketsApi.deskDrop(key))}>Drop</button>
                  <button type="button" onClick={() => setDropping(false)}>Cancel</button>
                </>
              ) : (
                <button type="button" className="danger" disabled={busy} onClick={() => setDropping(true)}>Drop</button>
              ))}
          </div>
          {asking && (
            <div className="tk-desk-ask">
              <textarea aria-label="The changes you want" rows={3} maxLength={2000} placeholder="What should the plan do differently?" value={words} onChange={(e) => setWords(e.target.value)} />
              <div className="tk-desk-actions">
                <button type="button" className="primary" disabled={busy || !words.trim()} onClick={() => void act(() => ticketsApi.deskChanges(key, words.trim()))}>Send</button>
                <button type="button" onClick={() => setAsking(false)}>Cancel</button>
              </div>
            </div>
          )}
        </>
      ) : (
        error ? <div className="tk-error" role="alert">{error}</div> : <p className="tk-desk-loading">Reading the plan...</p>
      )}
    </section>
  );
}
