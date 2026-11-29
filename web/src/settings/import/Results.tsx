// The result of a preview or an import: the counts, then one row per session with its reason (import.md section 6).
import { Badge, type BadgeTone } from "../ui";
import { counts, type Job, type ResultStatus } from "./api";

const TONE: Record<ResultStatus, BadgeTone> = { imported: "ok", updated: "accent", skipped: "neutral", failed: "bad" };
/** What a preview says of a session that would be imported. */
const WOULD: Partial<Record<ResultStatus, string>> = { imported: "would import", updated: "would update" };
const SHOWN = 300;

export default function Results({ job }: { job: Job }) {
  const n = counts(job.results);
  const word = (s: ResultStatus) => (job.dryRun ? (WOULD[s] ?? s) : s);
  const pct = job.total > 0 ? Math.round((job.done / job.total) * 100) : job.state === "running" ? 0 : 100;
  return (
    <div data-job-state={job.state}>
      <div className="imp-progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-label="Progress">
        <div style={{ width: `${pct}%` }} />
      </div>
      <p className="hint" aria-live="polite">
        {job.state === "running" ? `${job.dryRun ? "Looking at" : "Importing"} ${job.done} of ${job.total}...` : job.state === "failed" ? "Stopped." : job.dryRun ? `Looked at ${job.total} sessions. Nothing was written.` : `Done: ${job.total} sessions looked at.`}
      </p>
      {job.error && (
        <p className="imp-error" role="alert">
          {job.error}
        </p>
      )}
      <div className="imp-counts" aria-label="Counts">
        {(["imported", "updated", "skipped", "failed"] as ResultStatus[]).map((s) => (
          <Badge key={s} tone={TONE[s]}>
            <span>
              <span data-count={s}>{n[s]}</span> {word(s)}
            </span>
          </Badge>
        ))}
        {job.filtered > 0 && <Badge tone="neutral">{job.filtered} left out by the period, the folders or because they are subagents</Badge>}
      </div>
      {job.results.length > 0 && (
        <div className="imp-results" aria-label="Sessions">
          {job.results.slice(0, SHOWN).map((r) => (
            <div className="imp-result" key={r.sessionId} data-status={r.status} data-session={r.sourceId}>
              <Badge tone={TONE[r.status]}>{word(r.status)}</Badge>
              <span className="imp-title">{r.title || r.sourceId}</span>
              <span className="hint">{r.messages} messages</span>
              {(r.reason || r.badLines > 0 || r.cutMessages > 0 || r.folder) && (
                <span className="imp-why">
                  {[r.reason, r.folder ? `folder ${r.folder}${r.project ? " (a project)" : ""}` : "", r.badLines ? `${r.badLines} lines unreadable` : "", r.cutMessages ? `${r.cutMessages} messages cut` : ""].filter(Boolean).join(" - ")}
                </span>
              )}
            </div>
          ))}
          {job.results.length > SHOWN && <p className="hint">{job.results.length - SHOWN} more are not listed here.</p>}
        </div>
      )}
    </div>
  );
}
