// Media jobs (docs/specs/media.md section 9): the `::job{...}` marker of a tool result, the job as `GET /api/media/jobs/:id` gives it,
// and a small store the `mediaJob` event keeps current. Everything a provider said (an error) is text only.
import { useSyncExternalStore } from "react";
import { api } from "./api";

export type JobState = "submitting" | "running" | "downloading" | "done" | "failed" | "refused" | "cancelled" | "timed_out" | "lost" | "paid_not_stored";

export interface MediaJob {
  id: string;
  sessionId: string;
  kind: "video" | "music";
  provider: string;
  model: string;
  state: JobState;
  prompt: string;
  params: { seconds?: number; aspect?: string; resolution?: string; instrumental?: boolean };
  artifact: string | null;
  error: string | null;
  sync: boolean;
  estimate: string;
  createdAt: string;
  deadlineAt: string;
  updatedAt: string;
}

export interface JobMarker {
  id: string;
  kind: "video" | "music";
}

const LINE = /^::job\{(.*)\}$/;
const ID = /^mj_[0-9a-f]{8}$/;

/** The job markers of a tool result and the text without them. A line that is not a well-formed marker stays text. */
export function splitJobMarkers(content: string): { jobs: JobMarker[]; text: string } {
  if (!content.includes("::job{")) return { jobs: [], text: content };
  const jobs: JobMarker[] = [];
  const rest: string[] = [];
  for (const line of content.split("\n")) {
    const m = LINE.exec(line.trim());
    const attrs = m ? Object.fromEntries([...m[1].matchAll(/([a-z]+)="([^"]*)"/g)].map((x) => [x[1], x[2]])) : null;
    if (attrs && ID.test(attrs.id ?? "") && (attrs.kind === "video" || attrs.kind === "music")) jobs.push({ id: attrs.id, kind: attrs.kind });
    else rest.push(line);
  }
  return { jobs, text: rest.join("\n").trim() };
}

export const OPEN_STATES: JobState[] = ["submitting", "running", "downloading"];

const STATE_WORDS: Record<JobState, string> = {
  submitting: "Sending",
  running: "Running",
  downloading: "Keeping the result",
  done: "Done",
  failed: "Failed",
  refused: "Refused",
  cancelled: "Cancelled",
  timed_out: "Timed out",
  lost: "Lost",
  paid_not_stored: "Paid, not stored",
};

export function stateWord(s: JobState): string {
  return STATE_WORDS[s] ?? s;
}

let jobs: Record<string, MediaJob> = {};
const subs = new Set<() => void>();
const asked = new Set<string>();

function put(job: MediaJob) {
  jobs = { ...jobs, [job.id]: job };
  subs.forEach((f) => f());
}

/** The routes of one job, asked for one conversation (the daemon answers 404 for a job of another one: review S7). */
function jobPath(id: string, sessionId: string, action = ""): string {
  return `/api/media/jobs/${id}${action}?session=${encodeURIComponent(sessionId)}`;
}

/** Reads a job of `sessionId` from the daemon (once per id unless `again`). */
export function loadJob(id: string, sessionId: string, again = false): void {
  if (asked.has(id) && !again) return;
  asked.add(id);
  api.get<MediaJob>(jobPath(id, sessionId)).then(put, () => {
    asked.delete(id);
  });
}

/** `mediaJob`: a job changed; it is read again for its own conversation. */
export function onMediaJob(ev: { jobId: string; sessionId: string }) {
  if (ID.test(ev.jobId) && ev.sessionId) loadJob(ev.jobId, ev.sessionId, true);
}

export async function cancelJob(id: string, sessionId: string): Promise<void> {
  put(await api.post<MediaJob>(jobPath(id, sessionId, "/cancel"), {}));
}

export async function retryJob(id: string, sessionId: string): Promise<void> {
  put(await api.post<MediaJob>(jobPath(id, sessionId, "/retry"), {}));
}

export function useJob(id: string): MediaJob | undefined {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => jobs[id],
  );
}

/** `1:05` since the start, from the daemon's times. */
export function elapsed(job: MediaJob, now: number): string {
  const start = Date.parse(job.createdAt);
  const end = OPEN_STATES.includes(job.state) ? now : Date.parse(job.updatedAt);
  const s = Math.max(0, Math.round(((Number.isFinite(end) ? end : now) - (Number.isFinite(start) ? start : now)) / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}
