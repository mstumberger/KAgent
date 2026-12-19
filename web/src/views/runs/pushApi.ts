// The push step of a run (workflows.md section 30.8): the card's facts and the owner's answer. Only the owner's route answers a card.
import { api } from "../../api";
import type { Run } from "./api";

export type PushState = "asking" | "pushed" | "denied" | "failed" | "refused";

export interface PushFacts {
  remote: string;
  host: string;
  path: string;
  branch: string;
  sha: string;
  previous?: string;
  commits: { sha: string; subject: string }[];
  commitCount: number;
  files: number;
}

export type PullState = "asking" | "opened" | "denied" | "failed" | "no_forge" | "refused";

/** The pull request step's card (workflows.md section 30.9). */
export interface PullEntry {
  state: PullState;
  request: { base: string; head: string; title: string; body: string };
  fingerprint: string;
  number?: number;
  url?: string;
  reason: string;
}

export interface PushEntry {
  task: string;
  n: number;
  state: PushState;
  facts?: PushFacts;
  fingerprint: string;
  reason: string;
  pushed?: string;
  pushedAt?: string;
  pullRequest?: PullEntry;
  /** When the push failed or the owner reopened the failed card. */
  failedAt?: string;
  /** "first push to this address", "the address differs from the last push of this project", or none (the same). */
  addressNote?: string;
}

/** How long a failed card guards KAgent's window and keeps Push live (the daemon's FAILED_GUARD_HOURS). */
export const FAILED_GUARD_MS = 24 * 3600 * 1000;

/** A failed card too old to push without being reopened (no time recorded: old), as the daemon decides it. */
export function stale(e: PushEntry, now = Date.now()): boolean {
  return e.state === "failed" && (!e.failedAt || now - Date.parse(e.failedAt) > FAILED_GUARD_MS);
}

const enc = encodeURIComponent;

export const pushApi = {
  answer: (id: string, task: string, fingerprint: string, approve: boolean) => api.post<Run>(`/api/runs/${enc(id)}/pushes/${enc(task)}`, { fingerprint, approve }),
  reopen: (id: string, task: string) => api.post<Run>(`/api/runs/${enc(id)}/pushes/${enc(task)}/reopen`, {}),
  answerPull: (id: string, task: string, fingerprint: string, approve: boolean) => api.post<Run>(`/api/runs/${enc(id)}/pulls/${enc(task)}`, { fingerprint, approve }),
};
