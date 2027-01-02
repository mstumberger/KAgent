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

/** What the daemon says a ticket still lacks (factory.md section 8.3): the page shows it and decides nothing. */
export interface Missing {
  item: "project" | "doneWhen";
  question: string;
}

export type Kind = "note" | "project" | "machine" | "self";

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
  kind?: Kind;
  /** Computed by the daemon. */
  ready?: boolean;
  /** Left out by the daemon while nothing is missing. */
  missing?: Missing[];
  /** The text came from outside (a captured page, a mailbox watch's reader, a check): the window draws its links as text. */
  outsideText?: boolean;
  notes: { at: string; by: "owner" | "agent"; text: string }[];
  history: { at: string; by: "owner" | "agent"; what: string }[];
  /** The desk's word on a listed ticket (factory.md section 12.11); left out while there is nothing to say. */
  desk?: DeskSummary;
  /** Left out by the daemon while there is none. */
  outOfLine?: Mark[];
  /** The ticket's Jira issue (tickets.md section 16.2); left out while there is none. */
  jira?: JiraRecord;
  createdAt: string;
  updatedAt: string;
}

export interface DeskSummary {
  phase: "queued" | "planning" | "planned" | "building" | "built" | "held";
  position: number | null;
  reason: string;
  /** Start would take it. */
  canStart: boolean;
}

/** What a ticket keeps of its Jira issue (tickets.md section 16.2). */
export interface JiraRecord {
  state: "creating" | "mirrored";
  label: string;
  site: string;
  project: string;
  key?: string;
  url?: string;
  at: string;
  sentDigest?: string;
}

/** A ticket that went off, said from facts (tickets.md section 15). */
export interface Signal {
  id: string;
  key: string;
  kind: "stale" | "reopened" | "files" | "plan";
  what: string;
  at: string;
  new: boolean;
}

export interface Proposal {
  id: string;
  key: string;
  kind: "priority" | "plan";
  what: string;
  from?: string;
  to?: string;
}

/** A live signal of a ticket's worker (tickets.md section 15.1): fixed words, never the worker's text. */
export interface WorkerSignal {
  key: string;
  worker: string;
  kind: "silent" | "looping" | "off_scope" | "over_budget" | "steered_ignored";
  what: string;
  at: string;
  /** The worker is a coder: looping, off scope and steered and ignored are not known for it. */
  external?: boolean;
}

export interface Signals {
  signals: Signal[];
  proposals: Proposal[];
  /** Absent from a daemon without them. */
  workerSignals?: WorkerSignal[];
  truncated: boolean;
  /** The record of what was said once cannot be read: nothing new is announced and `do` starts nothing (tickets.md section 15). */
  recordBroken?: boolean;
}

export interface TProject {
  id: string;
  path: string | null;
  name: string;
  prefix: string;
  count: number;
  /** A move to todo starts a plan here (factory.md section 12.11). */
  autoStart?: boolean;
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
  phase: "waiting" | "planning" | "planned" | "failed" | "building" | "built" | "dropped";
  round: number;
  reason: string;
  planRun: string | null;
  planSession: string | null;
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
  /** A ticket for this computer: its "plan" is the report of a research run, with no Go (factory.md section 5.12). */
  research?: boolean;
  /** What Go starts when the owner does not pick (desk.build), and the team's workflow (factory.md section 7.1). */
  build?: DeskBuild;
  teamWorkflow?: string;
  /** Who builds this ticket, as the owner chose on it (factory.md section 10.6). */
  ticketBuild?: DeskBuild | null;
  /** What the check after a self build found (factory.md section 10.8). */
  afterBuild?: AfterBuild | null;
  /** The model the plan run and the build asked for and the one the run reported (coders.md section 3.2). */
  planModel?: ModelRun | null;
  buildModel?: ModelRun | null;
  /** The model Claude Code alone would build the waiting plan with (factory.md section 5.6). */
  buildChoice?: { model: string | null; source: "plan" | "fallback" | "setting" | "security"; recommended: string | null; reason: string | null } | null;
}

/** `GET /api/desk/queue` (factory.md section 12.6). */
export interface DeskQueueView {
  paused: boolean;
  why: string;
  items: { key: string; title: string | null; state: "queued" | "started" | "held"; position: number; reason: string }[];
  goes: { key: string }[];
  unsaved: string | null;
}

/** `POST /api/tickets/:key/move`: out of the Inbox (factory.md section 12.11). */
export interface MoveBody {
  project: string;
  kind: Kind;
  doneWhen?: string[];
}

export interface ModelRun {
  asked: string | null;
  /** Null: the tool did not report one. */
  used: string | null;
  differs: boolean;
}

/** The second check of a self build: safety files in its diff, and what changed of the owner's branches and checkout. */
export interface AfterBuild {
  run: string;
  paths: string[];
  outside: string[];
  planNamed: boolean;
  at: string;
}

/** Claude Code alone, or the team of `desk.teamWorkflow`. */
export type DeskBuild = "single" | "team";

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
  kind: Kind;
}>;

export interface NewTicket extends Change {
  title: string;
  project?: string | null;
}

/** The daemon's check of a draft (`POST /api/tickets/check`). */
export interface Check {
  ready: boolean;
  missing: Missing[];
}

export const ticketsApi = {
  list: () => api.get<Listing>("/api/tickets"),
  check: (body: { kind?: Kind; project?: string | null; doneWhen?: string[] }) => api.post<Check>("/api/tickets/check", body),
  create: (body: NewTicket) => api.post<Ticket>("/api/tickets", body),
  change: (key: string, body: Change) => api.put<Ticket>(`/api/tickets/${encodeURIComponent(key)}`, body),
  move: (key: string, body: MoveBody) => api.post<{ ticket: Ticket; from: Ticket }>(`/api/tickets/${encodeURIComponent(key)}/move`, body),
  align: (key: string, mark: string, action: "accept" | "dismiss") => api.post<Ticket>(`/api/tickets/${encodeURIComponent(key)}/align`, { mark, action }),
  signals: () => api.get<Signals>("/api/tickets/signals"),
  answerProposal: (id: string, action: "accept" | "refuse") => api.post<{ ok: boolean }>("/api/tickets/proposals", { id, action }),
  setAsideRecord: () => api.post<{ ok: boolean; setAside?: string }>("/api/tickets/signals/set-aside", {}),
  related: (key: string) => api.get<RelatedWork>(`/api/tickets/${encodeURIComponent(key)}/related`),
  remove: (key: string) => api.del<void>(`/api/tickets/${encodeURIComponent(key)}`),
  desk: (key: string) => api.get<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk`),
  deskPlan: (key: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/plan`, {}),
  /** Go (factory.md sections 5.6 and 7.1): `build` is the owner's choice beside it; absent, `desk.build` decides. */
  deskGo: (key: string, planHash: string, build?: DeskBuild) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/go`, build ? { planHash, build } : { planHash }),
  deskChanges: (key: string, text: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/changes`, { text }),
  deskDrop: (key: string) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/drop`, {}),
  /** The owner looked at a ticket that waits and queues it as it is now (factory.md section 12.6). */
  deskStart: (key: string) => api.post<DeskQueueView>(`/api/tickets/${encodeURIComponent(key)}/desk/start`, {}),
  /** Stop of a plan run (a subagent of the desk's session) and of a build (a workflow run). */
  stopPlan: (session: string, run: string) => api.post<unknown>(`/api/sessions/${encodeURIComponent(session)}/subagents/${encodeURIComponent(run)}/stop`, {}),
  stopBuild: (run: string) => api.post<unknown>(`/api/runs/${encodeURIComponent(run)}/stop`, {}),
  queue: () => api.get<DeskQueueView>("/api/desk/queue"),
  queueTurn: (to: "pause" | "resume") => api.post<DeskQueueView>(`/api/desk/${to}`, {}),
  /** Who builds this ticket, kept on it (factory.md section 10.6). */
  deskBuild: (key: string, build: DeskBuild) => api.post<DeskView>(`/api/tickets/${encodeURIComponent(key)}/desk/build`, { build }),
};

export function errorMessage(e: unknown): string {
  return e instanceof ApiError ? e.message : e instanceof Error ? e.message : String(e);
}
