// Watching a pushed task's pull request (pr-readiness.md section 8): read only, with the owner's own gh login. The daemon's routes are
// owner routes; every string that came from GitHub (a check name) is shown as text, and the link is built by the daemon from validated parts.
import { api } from "../../api";

export type Verdict = "ready" | "waiting" | "blocked" | "merged" | "closed";

export interface Reason {
  code: string;
  /** Failing checks (cleaned, cut): text only. */
  names?: string[];
  more?: number;
}

export interface WatchStatus {
  verdict: Verdict;
  reasons: Reason[];
  notes: string[];
  head: string;
  readAt: string;
}

export type WatchState = { kind: "watching" } | { kind: "paused"; code: string; until?: string | null } | { kind: "ended"; code: string };

export interface Watch {
  id: string;
  run: string;
  task: string;
  repo: string;
  number: number;
  branch: string;
  base?: string;
  started: string;
  endsAt: string;
  state: WatchState;
  status?: WatchStatus | null;
  checkedAt?: string | null;
  lastError: string;
  /** Built by the daemon: https://github.com/<owner>/<name>/pull/<number>. */
  link: string;
  /** The fixed sentences of the reasons and the notes, made by the daemon. */
  phrases?: string[];
  notePhrases?: string[];
  headShort?: string;
}

export interface Overview {
  enabled: boolean;
  ghStatus: { state: "found" | "refused" | "missing"; path?: string; why?: string };
  calls: { used: number; cap: number; resetsAt?: string | null };
  watches: Watch[];
}

const enc = encodeURIComponent;
const base = (run: string, task: string) => `/api/runs/${enc(run)}/pulls/${enc(task)}/watch`;

export const readinessApi = {
  overview: () => api.get<Overview>("/api/readiness"),
  watch: (run: string, task: string, pr: string) => api.post<Watch>(base(run, task), { pr }),
  check: (run: string, task: string) => api.post<Watch>(`${base(run, task)}/check`),
  stop: (run: string, task: string) => api.del<Watch>(base(run, task)),
};

/** Only an https link to github.com is a link; anything else is text. */
export const safeLink = (url: string): string | null => (/^https:\/\/github\.com\/[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+\/pull\/[1-9][0-9]{0,8}$/.test(url) ? url : null);

const END_WORDS: Record<string, string> = {
  merged: "merged",
  closed: "closed without a merge",
  timeLimit: "stopped after its time limit",
  stopped: "stopped by you",
  notKagents: "not KAgent's branch: not watched",
  notFound: "not found for your gh login",
};
const PAUSE_WORDS: Record<string, string> = {
  off: "watching is switched off",
  ghMissing: "gh is not usable",
  notLoggedIn: "gh is not logged in",
  rateLimited: "waiting for GitHub's rate limit",
  errors: "too many failed readings",
};

/** The word of a watch's state, from fixed tables. */
export function stateWord(w: Watch): string {
  if (w.state.kind === "ended") return `Ended: ${END_WORDS[w.state.code] ?? "ended"}`;
  if (w.state.kind === "paused") return `Paused: ${PAUSE_WORDS[w.state.code] ?? "paused"}`;
  const v = w.status?.verdict;
  return v === "ready" ? "Ready" : v === "blocked" ? "Blocked" : v === "waiting" ? "Waiting" : "Not read yet";
}

/** "checked 3 min ago" from the time of the last reading. */
export function ago(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return "not read yet";
  const min = Math.max(0, Math.floor((now - Date.parse(iso)) / 60000));
  return min === 0 ? "checked just now" : `checked ${min} min ago`;
}
