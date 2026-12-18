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

export interface PushEntry {
  task: string;
  n: number;
  state: PushState;
  facts?: PushFacts;
  fingerprint: string;
  reason: string;
  pushed?: string;
  pushedAt?: string;
}

const enc = encodeURIComponent;

export const pushApi = {
  answer: (id: string, task: string, fingerprint: string, approve: boolean) => api.post<Run>(`/api/runs/${enc(id)}/pushes/${enc(task)}`, { fingerprint, approve }),
};
