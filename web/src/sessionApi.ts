// The session types and the calls that change one session (api.md sections 2, 6 and 8).
// `api.ts` re-exports this file, so no importer changes.
import { api, type Message } from "./api";

/** A compaction by hand (compaction.md section 4): everything before the last user message of the session is summarized. */
export function requestCompaction(id: string): Promise<CompactResult> {
  return api.post<CompactResult>(`/api/sessions/${id}/compact`, {});
}

/** How the last turn ended (api.md section 21); `running` is never drawn. */
export interface LastTurn {
  turnId: string;
  status: "running" | "completed" | "failed" | "cancelled";
  error?: string;
  class?: "quota" | "key" | "busy" | "down" | "other";
  model: string;
  at: string;
  /** The work the owner stopped is still paused after this turn (agent-loop.md H.2a). */
  paused?: boolean;
}

/** The goal of a conversation (session-goal.md section 3). */
export interface Goal {
  text: string;
  state: "active" | "paused" | "done" | "blocked";
  turns: number;
  maxTurns: number;
  inTurn?: boolean;
  reason?: string | null;
  setAt: string;
  endedAt?: string | null;
}

export interface SessionMeta {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  messageCount: number;
  /** From compaction (compaction.md section 4): the summary of the first `summaryUpto` stored messages. */
  summary?: string | null;
  summaryUpto?: number | null;
  /** The session's todo list (plan-todo.md section 1); empty while there is none. */
  todo?: TodoItem[];
  /** Plan mode (plan-todo.md section 2): on while the session plans; `approvedPlan` is the plan the owner approved last. */
  planning?: boolean;
  approvedPlan?: { path: string; text: string; approvedAt?: string } | null;
  /** The workflow chosen for this conversation (flows.md section 1): while set, the next message starts a run of it. */
  workflow?: string | null;
  /** The model and the effort this conversation chose (picker.md section 2); `null`: the default. */
  model?: string | null;
  reasoningLevel?: string | null;
  /** The folder attached to the conversation (sidebar.md section 2): an absolute canonical path, or none. */
  project?: string | null;
  /** The session stands in the section "Pinned" of the sidebar. */
  pinned?: boolean;
  /** The line "Images are sent to <provider>." was shown in this conversation (vision.md section 2). */
  imagesNoticeShown?: boolean;
  /** Put away by the owner (shell.md section 5): listed under "Archived", left out of the search. */
  archived?: boolean;
  /** The owner chose the title: the automatic ones do not replace it. */
  renamed?: boolean;
  /** "Record for tests" is on for this conversation (agent-loop.md G.2). */
  recordForTests?: boolean;
  /** How the last turn ended; not a message. */
  lastTurn?: LastTurn | null;
  /** The conversation was imported from another tool (import.md section 3): its first `messages` stored messages are the import. */
  imported?: { source: string; sourceId: string; label: string; messages: number; importedAt: string } | null;
  /** The conversation this one was forked from (fork.md section 2): its id, its title then, and the message index of the fork. */
  forkedFrom?: { session: string; title: string; messageIndex: number } | null;
  /** Where the conversation came from; `mail` is the answers of a mailbox watch (mail-watch.md section 8). */
  origin?: string;
  /** The goal the daemon works towards in this conversation, or none (session-goal.md). */
  goal?: Goal | null;
}

/** One item of a session's todo list (api.md section 6). */
export interface TodoItem {
  content: string;
  status: "pending" | "in_progress" | "completed";
  priority: "high" | "medium" | "low";
}

/** Replace the todo list of a session; an empty list clears it. The daemon normalises what it receives and answers with the stored list. */
export function putTodo(id: string, items: TodoItem[]): Promise<{ items: TodoItem[] }> {
  return api.put(`/api/sessions/${id}/todo`, { items });
}

/** Put a session in or out of plan mode ("Cancel plan" sends `{active: false}`); the answer is its flag. */
export function postPlan(id: string, active: boolean): Promise<{ planning: boolean }> {
  return api.post(`/api/sessions/${id}/plan`, { active });
}

/** Choose (`name`) or clear (`null`) the workflow of a conversation (flows.md section 1). */
export function postWorkflow(id: string, name: string | null): Promise<{ workflow: string | null }> {
  return api.post(`/api/sessions/${id}/workflow`, { name });
}

/** The answer of `POST /api/sessions/:id/compact`: `keptMessages` stored messages follow the summary unchanged. */
export interface CompactResult {
  summary: string;
  keptMessages: number;
}

export interface Session {
  meta: SessionMeta;
  messages: Message[];
}


/** Attach a folder to a session, or detach it with `null`; the answer is the meta. A refusal is an `ApiError` with the daemon's message. */
export function putProject(id: string, path: string | null): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/project`, { path });
}

/** Pin or unpin a session; the answer is the meta. */
export function putImagesNotice(id: string): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/images-notice`, {});
}

/** Rename a session (1 to 120 characters); the answer is the meta. A refusal is an `ApiError` with the daemon's message. */
export function putTitle(id: string, title: string): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/title`, { title });
}

/** Archive or unarchive a session; the answer is the meta. 409 while it runs. */
export function putArchive(id: string, archived: boolean): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/archive`, { archived });
}

/** Switch "Record for tests" (agent-loop.md G.2); the answer is the meta. */
export function putRecording(id: string, on: boolean): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/recording`, { on });
}

/** The recording of a conversation, redacted; the owner's own words only with `ownerText` (the owner confirmed). 404 while nothing was recorded. */
export function getRecording(id: string, ownerText: boolean): Promise<unknown> {
  return api.get(`/api/sessions/${id}/recording${ownerText ? "?confirm=owner-text" : ""}`);
}

export function putPin(id: string, pinned: boolean): Promise<SessionMeta> {
  return api.put(`/api/sessions/${id}/pin`, { pinned });
}

/** A folder of `GET /api/projects` (sidebar.md section 3). */
export interface ProjectView {
  path: string;
  name: string;
  agentsMd: boolean;
  /** A move to todo starts a plan here (factory.md section 12.11): the daemon's answer. */
  autoStart?: boolean;
}

/** A project the owner added: an entry of `projects.json` (sidebar.md section 12). */
export interface AddedProject {
  path: string;
  name: string;
  addedAt: string;
  hidden: boolean;
  coderProfile: string;
  note: string;
  autoStart?: boolean;
}

export function getProjects(): Promise<{ roots: string[]; projects: ProjectView[]; added?: AddedProject[]; available?: ProjectView[] }> {
  return api.get("/api/projects");
}

/** Hide or show an added project (`PATCH /api/projects/{name}`); the answer is the entry. */
export function patchProjectHidden(name: string, hidden: boolean): Promise<AddedProject> {
  return api.patch(`/api/projects/${encodeURIComponent(name)}`, { hidden });
}

/** Fork a conversation at a message, or fork it for an edit (fork.md section 3). A refusal is an `ApiError` with the daemon's message. */
export function postFork(id: string, messageIndex: number, name: string, edit: boolean): Promise<{ session: SessionMeta; original: SessionMeta }> {
  return api.post(`/api/sessions/${id}/fork`, edit ? { messageIndex, name, edit: true } : { messageIndex, name });
}
