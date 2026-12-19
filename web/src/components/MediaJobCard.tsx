// A media job under its tool call (docs/specs/media.md section 9.5): what it makes, where it is, the time since it started, Cancel while it
// is open and Retry when it was paid and not stored. When it is done it draws the artifact's card. The job's error is the provider's text:
// shown as text only.
import { useEffect, useState } from "react";
import ArtifactCard from "./ArtifactCard";
import { cancelJob, elapsed, loadJob, OPEN_STATES, retryJob, stateWord, useJob, type JobMarker } from "../mediaJobs";
import { notify } from "./toasts";
import "./artifact.css";

export default function MediaJobCard({ sessionId, marker }: { sessionId: string | null; marker: JobMarker }) {
  // A job of another conversation is not shown here, whatever a marker says (review S7).
  const read = useJob(marker.id);
  const job = read && read.sessionId === sessionId ? read : undefined;
  const [now, setNow] = useState(() => Date.now());
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (sessionId) loadJob(marker.id, sessionId);
  }, [marker.id, sessionId]);
  const open = !job || OPEN_STATES.includes(job.state);
  useEffect(() => {
    if (!open) return;
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [open]);

  const act = (what: "cancel" | "retry") => {
    if (busy || !sessionId) return;
    setBusy(true);
    (what === "cancel" ? cancelJob(marker.id, sessionId) : retryJob(marker.id, sessionId))
      .catch((e: unknown) => notify(e instanceof Error ? e.message : String(e)))
      .finally(() => setBusy(false));
  };

  const what = marker.kind === "video" ? "Video" : "Music";
  const detail = job?.kind === "video" && job.params.seconds ? ` - ${job.params.seconds} s, ${job.params.aspect ?? "16:9"}, ${job.params.resolution ?? "720p"}` : "";
  const bad = job && ["failed", "refused", "timed_out", "lost", "paid_not_stored"].includes(job.state);
  const artifactKind = marker.kind === "video" ? "video" : "audio";
  return (
    <div className="media-job" data-job={marker.id} data-state={job?.state ?? "loading"}>
      <div className={`media-job-head${bad ? " media-job-bad" : ""}`} role="status" aria-live="polite">
        <span className="media-job-kind">{what}{detail}</span>
        <span className="media-job-state">{job ? stateWord(job.state) : "Loading"}</span>
        {job && <span className="media-job-time" aria-label="time since it started">{elapsed(job, now)}</span>}
        <span className="media-job-actions">
          {job && (job.state === "submitting" || job.state === "running") && (
            <button type="button" className="artifact-btn" disabled={busy} onClick={() => act("cancel")}>
              Cancel
            </button>
          )}
          {job?.state === "paid_not_stored" && (
            <button type="button" className="artifact-btn" disabled={busy} onClick={() => act("retry")}>
              Retry
            </button>
          )}
        </span>
      </div>
      {job && (job.sync && open ? <p className="media-job-note">Held as one call: a restart of KAgent loses it, and it counts as spent.</p> : null)}
      {job && job.estimate && open ? <p className="media-job-note">{job.estimate} - {job.model}</p> : null}
      {job?.error && job.state !== "done" ? <p className="media-job-error">{job.error.slice(0, 300)}</p> : null}
      {job?.state === "done" && job.artifact ? (
        <ArtifactCard sessionId={sessionId} fromJob marker={{ id: job.artifact, kind: artifactKind, w: 0, h: 0, s: job.params.seconds ?? null, aspect: job.params.aspect }} />
      ) : null}
    </div>
  );
}
