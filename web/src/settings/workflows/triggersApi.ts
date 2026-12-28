// The routes of the event triggers (api.md section 35) and their shapes. The text of an event is a stranger's: it is only ever shown as text.
import { api } from "../../api";
import type { Decision, Policy } from "../../views/tasks/api";

export type Outcome = "done" | "failed" | "stopped";
export type PrEvent = "pr_opened" | "pr_updated" | "checks_failed" | "review_submitted";

export type Source =
  | { type: "run"; workflows: string[]; outcomes: Outcome[]; project: string | null }
  | { type: "github"; repositories: string[]; events: PrEvent[]; labels: string[]; branches: string[]; ignoreBots: boolean; ignoreDrafts: boolean; pollMinutes: number };

/** The policy of a schedule without `missed`, and the most runs of a day. */
export type TriggerPolicy = Omit<Policy, "missed"> & { maxPerDay: number };

export const DEFAULT_TRIGGER_POLICY: TriggerPolicy = { overlap: "skip", cooldownSec: 0, cooldownFrom: "start", failedCounts: true, maxPerDay: 20 };

/** The closed record of an event (triggers.md section 3). */
export type EventRecord =
  | { source: "github"; repository: string; number: number; event: PrEvent; branch: string; commit: string; review?: string; author: string; bot: boolean; draft: boolean; fork: boolean; stranger: boolean; labels: string[]; title: string }
  | { source: "run"; run: string; workflow: string; outcome: Outcome; project: string; title: string };

export interface Receipt {
  hash: string;
  key: string;
  at: string;
  state: "claimed" | "refused";
  event: EventRecord;
  reason?: string;
}

export interface Trigger {
  id: string;
  name: string;
  enabled: boolean;
  workflow: string;
  definitionHash: string;
  project: string;
  goal: string;
  source: Source;
  policy: TriggerPolicy;
  /** An approval card of a tool in its runs: denied at once, or it waits. */
  onApproval: "deny" | "wait";
  /** Its signature does not hold: it is off until the whole form is saved. */
  problem: string | null;
  definitionChanged: boolean;
  /** What changed since the approval, in words. */
  changed: string | null;
  workflowProblem: string | null;
  sourceText: string;
  lastStart: { at: string; run: string } | null;
  unstarted: Receipt[];
  mismatch: { key: string; at: string } | null;
  queued: { key: string; at: string } | null;
  poll: { at: string | null; problem: string | null } | null;
}

export interface TriggerList {
  triggers: Trigger[];
  workflows: { name: string; hash: string }[];
  /** The permission mode now: saving approves it too. */
  permissionMode: string;
  problem: string | null;
}

export type TriggerBody = Pick<Trigger, "name" | "workflow" | "definitionHash" | "project" | "goal" | "source" | "policy" | "onApproval">;

const at = (id: string) => `/api/triggers/${encodeURIComponent(id)}`;
export const triggersApi = {
  list: () => api.get<TriggerList>("/api/triggers"),
  create: (body: TriggerBody) => api.post<Trigger>("/api/triggers", body),
  update: (id: string, body: Partial<TriggerBody> & { enabled?: boolean }) => api.put<Trigger>(at(id), body),
  remove: (id: string) => api.del<void>(at(id)),
  decisions: (id: string) => api.get<{ decisions: Decision[] }>(`${at(id)}/decisions`),
  startNow: (id: string, hash: string) => api.post<{ run: string }>(`${at(id)}/receipts/${hash}/start`),
  dismiss: (id: string) => api.post<Trigger>(`${at(id)}/mismatch/dismiss`),
};
