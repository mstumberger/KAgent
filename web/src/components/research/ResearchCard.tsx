// The researches of the open conversation (research.md section 1): a card while one runs, or when a restart cut it off, and the line that
// stands in the conversation for a finished report.
import { useEffect, useLayoutEffect } from "react";
import { chargeText } from "../../contextUsage";
import Icon from "../Icon";
import { openTab, researchTab } from "../work/state";
import { DEPTH_NAMES, hideCard, loadResearch, progressText, stopResearch, useResearch, writeReport, type ResearchJob } from "./research";
import "./research.css";

export default function ResearchCards({ session, onGrow }: { session: string | null; onGrow: () => void }) {
  const { jobs, hidden, seen } = useResearch();
  useEffect(() => {
    // A daemon without the route, or a deleted conversation: no cards.
    if (session) loadResearch(session).catch(() => undefined);
  }, [session]);
  const shown = (session ? (jobs[session] ?? []) : []).filter((j) => !hidden.includes(j.id) && (j.state === "running" || j.state === "interrupted" || (j.state === "failed" && seen.includes(j.id))));
  const count = shown.length;
  useLayoutEffect(() => {
    if (count > 0) onGrow();
  }, [count, onGrow]);
  if (!session) return null;
  return shown.map((j) => <Card key={j.id} session={session} job={j} />);
}

function Card({ session, job }: { session: string; job: ResearchJob }) {
  const running = job.state === "running";
  const most = job.maxCost ? ` of at most ${job.maxCost} ${job.currency}` : "";
  return (
    <section className="research-card" data-state={job.state} data-research={job.id} aria-label="Deep research">
      <div className="research-line">
        <Icon name="search" size={14} />
        <span className="research-question" title={job.question}>
          {job.question}
        </span>
        {running ? (
          <button type="button" className="danger" title="Write the report from what was found; pressed again, end without one" onClick={() => void stopResearch(session, job.id)}>
            Stop
          </button>
        ) : (
          <button type="button" className="research-hide" aria-label="Close" onClick={() => hideCard(job.id)}>
            <Icon name="close" size={12} />
          </button>
        )}
      </div>
      <div className="research-status" role="status">
        <span className="research-step">{progressText(job)}</span>
        <span className="research-depth">{DEPTH_NAMES[job.depth] ?? job.depth}</span>
        <span>
          {job.pages} of {job.maxPages} pages
        </span>
        <span className="research-spent">
          {chargeText(job.cost)}
          {most}
        </span>
      </div>
      {running && (
        <div className="research-bar" aria-hidden="true">
          <i style={{ width: `${job.step === "write" ? 100 : Math.min(100, (100 * job.pages) / job.maxPages)}%` }} />
        </div>
      )}
      {job.state === "interrupted" && (
        <button type="button" onClick={() => void writeReport(session, job.id)}>
          Write the report from what was found
        </button>
      )}
    </section>
  );
}

/** The report as it stands in the conversation: a line that opens it. */
export function ResearchNote({ session, id, question }: { session: string; id: string; question: string }) {
  return (
    <div className="bubble assistant research-done" data-report={id}>
      <Icon name="search" size={14} />
      <span className="research-question" title={question}>
        Research: {question}
      </span>
      <button type="button" onClick={() => openTab(researchTab(session, id, question))}>
        Open the report
      </button>
    </div>
  );
}
