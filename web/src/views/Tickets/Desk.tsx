// The desk of a ticket (factory.md sections 5.4 to 5.9): the plan Claude Code wrote, as markdown, and the owner's Plan, Go, Ask for
// changes and Drop. Go sends the hash of the plan this page shows: a plan or a ticket changed since is refused as stale. Who builds it is
// kept per ticket (section 10.6; a security ticket is built by Claude Code alone), and the check after a self build is shown first (10.8).
import { OutsideText } from "../../components/outsideText";
import { useEffect, useState } from "react";
import Markdown from "../../components/Markdown";
import { openSession } from "../../store";
import Select from "../../settings/Select";
import { errorMessage, ticketsApi, type DeskBuild, type DeskView, type ModelRun, type Ticket } from "./api";

const PHASE: Record<DeskView["phase"], string> = {
  waiting: "Waiting",
  planning: "Planning",
  planned: "Plan ready",
  failed: "No plan",
  building: "Building",
  built: "Build ended",
  dropped: "Dropped",
};

// A ticket for this computer (factory.md section 5.12): Claude Code researches it through KAgent's read-only tools; there is no Go.
const RESEARCH_PHASE: Record<DeskView["phase"], string> = {
  ...PHASE,
  planning: "Researching",
  planned: "Report ready",
  failed: "No report",
};

/** Shown for a ticket of kind project, self or machine; `stamp` changes when the ticket does, so the block is read again. */
const WHY = { plan: "as the plan recommends", fallback: "the plan recommended none", setting: "your setting", security: "a security ticket" };

/** What Claude Code alone would build the waiting plan with, before Go. The reason is the planner's words: text only. */
function ChoiceLine({ choice }: { choice: NonNullable<DeskView["buildChoice"]> }) {
  const other = choice.source !== "plan" && choice.recommended ? `; the plan recommends ${choice.recommended}` : "";
  return (
    <p className="tk-desk-reason" data-build-choice={choice.source}>
      Claude Code alone would build with {choice.model ?? "the profile's model"} ({WHY[choice.source]}
      {other}){choice.reason ? `. The plan's reason: ${choice.reason}` : ""}
    </p>
  );
}

/** Which model a run really used, as the run reported it; "not reported" is never guessed from what was asked. */
function ModelLine({ what, run }: { what: string; run: ModelRun }) {
  const asked = run.asked ? `asked for ${run.asked}` : "";
  return (
    <p className="tk-desk-reason" data-model-line={what.toLowerCase()} data-differs={run.differs ? "true" : undefined}>
      {what} model: {run.used ?? "not reported"}
      {asked && ` (${asked}${run.differs ? ", a different model was used" : ""})`}
    </p>
  );
}

interface Props {
  ticket: Ticket;
  /** Stop of a ticket that only waits in the queue: it goes back to the backlog, which takes its record out. */
  onUnqueue: () => Promise<void>;
}

export default function Desk({ ticket, onUnqueue }: Props) {
  const key = ticket.key;
  const [data, setData] = useState<{ key: string; view: DeskView } | null>(null);
  const [error, setError] = useState("");
  const [asking, setAsking] = useState(false);
  const [words, setWords] = useState("");
  const [dropping, setDropping] = useState(false);
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  // The owner's choice beside Go (factory.md sections 7.1 and 10.6): preset from the ticket's choice, then desk.build; kept on the ticket.
  const [build, setBuild] = useState<{ key: string; build: DeskBuild } | null>(null);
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
  const chosen: DeskBuild = (build && build.key === key ? build.build : null) ?? v?.ticketBuild ?? v?.build ?? "single";
  const after = v?.afterBuild ?? null;
  const flagged = !!after && (after.paths.length > 0 || after.outside.length > 0);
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
  const research = !!v?.research;
  const listed = ticket.desk;
  // What Stop stops: the plan run, the build, or the record that only waits.
  const stop = (): Promise<unknown> | null => {
    if (v?.phase === "planning" && v.planSession && v.planRun) return ticketsApi.stopPlan(v.planSession, v.planRun);
    if (v?.phase === "building" && v.buildRun) return ticketsApi.stopBuild(v.buildRun);
    return listed?.phase === "queued" ? onUnqueue() : null;
  };
  const canStop = v?.phase === "planning" || v?.phase === "building" || listed?.phase === "queued";
  // Start and Stop answer with something else than the desk's view: it is read again.
  const run = async (fn: () => Promise<unknown> | null) => {
    setBusy(true);
    try {
      await fn();
      setError("");
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setReload((n) => n + 1);
      setBusy(false);
    }
  };
  const title = research ? "Research" : "Plan";
  return (
    <section className="tk-field tk-desk" aria-label={title} data-phase={v?.phase ?? ""} data-research={research ? "true" : undefined}>
      <span>{title}</span>
      {v ? (
        <>
          <div className="tk-desk-head">
            <span className={`tk-phase ph-${v.phase}`}>{(research ? RESEARCH_PHASE : PHASE)[v.phase]}</span>
            {v.round > 0 && <span className="tk-by">round {v.round}</span>}
            {v.security && <span className="tk-sec" title={v.securityPaths.join(", ")}>security</span>}
            {v.planRun && (
              <button type="button" className="tk-linkbtn tk-desk-link" onClick={() => void openSession(v.planRun ?? "")}>{research ? "research run" : "plan run"}</button>
            )}
            {v.buildRun && <a className="tk-desk-link" href={`/runs/${encodeURIComponent(v.buildRun)}`}>build run</a>}
          </div>
          {after && (
            <div className={`tk-after${flagged ? " is-flagged" : ""}`} role={flagged ? "alert" : "status"} aria-label="Checked after the build">
              {after.outside.length > 0 && <p>Security: the build changed your checkout or branches ({after.outside.join("; ")}). KAgent did not undo it: look before anything else.</p>}
              {after.paths.length > 0 && <p>Security: this build changed the safety of the system ({after.paths.join(", ")}) {after.planNamed ? "as its plan said" : "although its plan named none"}: read these files first.</p>}
              {!flagged && <p>Checked after the build: no safety file changed, and your branches and checkout are as they were.</p>}
            </div>
          )}
          {v.planModel && <ModelLine what={research ? "Research" : "Plan"} run={v.planModel} />}
          {v.buildModel && <ModelLine what="Build" run={v.buildModel} />}
          {v.buildChoice && <ChoiceLine choice={v.buildChoice} />}
          {v.reason && v.reason !== listed?.reason && <p className="tk-desk-reason">{v.reason}</p>}
          {v.planBlocked && v.planBlocked !== v.reason && <p className="tk-desk-reason">{v.planBlocked}</p>}
          {v.security && v.phase === "planned" && <p className="tk-desk-reason">This plan touches the safety of the system ({v.securityPaths.join(", ") || "the label security"}): only your click here starts it.</p>}
          {v.stale && <p className="tk-desk-reason" role="status">The ticket changed after this plan was made: plan again before Go.</p>}
          {v.phase === "waiting" && !v.reason && !v.autoPlan && <p className="tk-desk-reason">Planning waits for your click (desk.autoPlan is off).</p>}
          {research && (
            <p className="tk-desk-note">
              Claude Code reads this computer through KAgent&apos;s read-only tools and changes nothing; what it reads goes to Anthropic. A change it recommends is made in chat with KAgent&apos;s own tools, each with your card.
            </p>
          )}
          {v.plan && (
            <div className="tk-plan" aria-label={research ? "The report" : "The plan"}>
              {/* A ticket made from a mail: the plan was written from the mail's words, so an address in it is text. */}
              <OutsideText value={ticket.outsideText === true}>
                <Markdown text={v.plan} />
              </OutsideText>
            </div>
          )}
          {error && <div className="tk-error" role="alert">{error}</div>}
          <div className="tk-desk-actions">
            {listed?.canStart && (
              <button type="button" className="primary" disabled={busy} onClick={() => void run(() => ticketsApi.deskStart(key))}>Start</button>
            )}
            {canStop && (
              <button type="button" disabled={busy} onClick={() => void run(stop)}>{listed?.phase === "queued" ? "Stop (back to Backlog)" : "Stop"}</button>
            )}
            {v.canPlan && (research || v.phase !== "planned" || v.stale) && (
              <button type="button" disabled={busy} onClick={() => void act(() => ticketsApi.deskPlan(key))}>
                {research ? (v.phase === "planned" ? "Research again" : "Research") : "Plan"}
              </button>
            )}
            {v.phase === "planned" && !research && (
              <div className="tk-desk-build">
                <span>Build</span>
                {v.security ? (
                  <span className="tk-desk-alone" title="A ticket marked security is built by Claude Code alone, on your click">Claude Code alone (security)</span>
                ) : (
                  <Select
                    aria-label="Who builds it"
                    value={chosen}
                    disabled={busy}
                    onChange={(e) => {
                      const next = e.target.value as DeskBuild;
                      setBuild({ key, build: next });
                      void ticketsApi.deskBuild(key, next).then((view) => setData({ key, view }), (err) => setError(errorMessage(err)));
                    }}
                  >
                    <option value="single">Claude Code alone</option>
                    <option value="team">the team ({v.teamWorkflow || "team-ticket"})</option>
                  </Select>
                )}
              </div>
            )}
            {v.phase === "planned" && !research && (
              <button type="button" className="primary" disabled={busy || !v.canGo || !v.planHash} onClick={() => void act(() => ticketsApi.deskGo(key, v.planHash ?? "", v.security ? "single" : chosen))}>Go</button>
            )}
            {v.phase === "planned" && !research && !asking && (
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
        error ? <div className="tk-error" role="alert">{error}</div> : <p className="tk-desk-loading">Reading the desk...</p>
      )}
    </section>
  );
}
