// The session review (factory.md section 9): findings of finished sessions; the owner accepts, drops or joins each.
import { api } from "../../api";
import type { Ticket } from "./api";

export type FindingKind = "failed_subagent" | "looping_subagent" | "repeated_call" | "double_approval" | "error_after_card" | "owner_correction" | "no_answer" | "self_knowledge" | "other";
export type FindingState = "proposed" | "accepted" | "dropped" | "joined";

export interface Finding {
  id: string;
  session: string;
  sessionTitle: string;
  kind: FindingKind;
  subject: string;
  cause: string;
  title: string;
  happened: string;
  evidence: { message: number; quote: string }[];
  ticket: { title: string; doneWhen: string[] };
  sure: "high" | "medium" | "low";
  by: "code" | "claude";
  state: FindingState;
  ticketKey?: string | null;
  createdAt: string;
  decidedAt?: string | null;
}

export interface SessionRow {
  id: string;
  title: string;
  outcome: "clean" | "reviewed" | "signals" | "skipped";
  findings: number;
  dropped: number;
  reason: string;
}

export interface ReviewView {
  enabled: boolean;
  sessionsPerDay: number;
  today: number;
  running: boolean;
  last: { startedAt: string; endedAt?: string | null; sessions: SessionRow[] } | null;
  findings: Finding[];
}

export const KIND_LABEL: Record<FindingKind, string> = {
  failed_subagent: "Failed subagent",
  looping_subagent: "Looping subagent",
  repeated_call: "Repeated call",
  double_approval: "Asked twice",
  error_after_card: "Error after approval",
  owner_correction: "Owner corrected",
  no_answer: "No answer",
  self_knowledge: "Did not know itself",
  other: "Other",
};

export const OUTCOME_LABEL: Record<SessionRow["outcome"], string> = {
  clean: "Clean, no run",
  reviewed: "Reviewed",
  signals: "Found by code only",
  skipped: "Skipped",
};

export const reviewApi = {
  get: () => api.get<ReviewView>("/api/review"),
  start: () => api.post<{ started: boolean; sessions: number }>("/api/review/start", {}),
  accept: (id: string) => api.post<{ finding: Finding; ticket: Ticket }>(`/api/review/findings/${encodeURIComponent(id)}/accept`, {}),
  drop: (id: string) => api.post<Finding>(`/api/review/findings/${encodeURIComponent(id)}/drop`, {}),
  join: (id: string, key: string) => api.post<Finding>(`/api/review/findings/${encodeURIComponent(id)}/join`, { key }),
};
