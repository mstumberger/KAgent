// The tickets routes (tickets.md section 4): the types and the client.
import { api, ApiError } from "../../api";

export type TState = "backlog" | "todo" | "in_progress" | "in_review" | "done" | "dropped";
export type Priority = "none" | "low" | "medium" | "high" | "urgent";
export type LinkKind = "conversation" | "commit" | "range" | "url" | "blocks";

export interface Link {
  kind: LinkKind;
  value: string;
  label: string;
}

/** A linked ticket changed and the owner has not aligned yet (tickets.md section 12). */
export interface Mark {
  id: string;
  source: string;
  kind: "state" | "scope" | "blocking";
  what: string;
  at: string;
}

export interface Ticket {
  key: string;
  /** The folder of the project, or null for the Inbox. */
  project: string | null;
  title: string;
  description: string;
  state: TState;
  priority: Priority;
  labels: string[];
  parent: string | null;
  links: Link[];
  assignee: string | null;
  doneWhen: string[];
  /** Absent: a legacy ticket (factory.md section 3.1). */
  kind?: "note" | "project" | "machine" | "self";
  /** Computed by the daemon. */
  ready?: boolean;
  notes: { at: string; by: "owner" | "agent"; text: string }[];
  history: { at: string; by: "owner" | "agent"; what: string }[];
  /** Left out by the daemon while there is none. */
  outOfLine?: Mark[];
  createdAt: string;
  updatedAt: string;
}

export interface TProject {
  id: string;
  path: string | null;
  name: string;
  prefix: string;
  count: number;
}

export interface RelatedItem {
  kind: "ticket" | "run" | "conversation" | "change";
  id: string;
  title: string;
  state?: string;
  why: string[];
  score: number;
}

export interface RelatedWork {
  key: string;
  related: RelatedItem[];
  truncated: boolean;
}

/** The desk's state of a ticket (factory.md section 5.4). */
export interface DeskView {
  key: string;
  kind: Ticket["kind"] | null;
  phase: "waiting" | "planning" | "planned" | "failed" | "building" | "dropped";
  round: number;
  reason: string;
  planRun: string | null;
  buildRun: string | null;
  security: boolean;
  securityPaths: string[];
  /** The plan as markdown: data from the planner, shown, never run. */
  plan: string | null;
  planHash: string | null;
  stale: boolean;
  autoPlan: boolean;
  canPlan: boolean;
  canGo: boolean;
  planBlocked: string | null;
}

export interface Listing {
  projects: TProject[];
  tickets: Ticket[];
}

/** What a PUT may carry (a field left out is kept; `parent` and `assignee` take null). */
export type Change = Partial<{
  title: string;
  description: string;
  state: TState;
  priority: Priority;
  labels: string[];
  parent: string | null;
  links: Link[];
  assignee: string | null;
  doneWhen: string[];
  note: string;
}>;

export interface NewTicket extends Change {
  title: string;
  project?: string | null;
}

export const ticketsApi = {
  list: () => api.get<Listing>("/api/tickets"),
  create: (body: NewTicket) => api.post<Ticket>("/api/tickets", body),
  change: (key: string, body: Change) => api.put<Ticket>(`/api/tickets/${encodeURIComponent(key)}`, body),
  align: (key: string, mark: string, action: "accept" | "dismiss") => api.post<Ticket>(`/api/tickets/${encodeURIComponent(key)}/align`, { mark, action }),
  related: (key: string) => api.get<RelatedWork>(`/api/tickets/${encodeURIComponent(key)}/related`),
  remove: (key: string) => api.del<void>(`/api/tickets/${encodeURIComponent(key)}`),
  desk: (key: string) => api.get<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk`),
  deskPlan: (key: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/plan`, {}),
  deskGo: (key: string, planHash: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/go`, { planHash }),
  deskChanges: (key: string, text: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/changes`, { text }),
  deskDrop: (key: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/drop`, {}),
};

export function errorMessage(e: unknown): string {
  return e instanceof ApiError ? e.message : e instanceof Error ? e.message : String(e);
}
