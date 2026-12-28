// The tasks routes (api.md section 6, automations.md section 5): the client and the types.
// Every route that changes the list answers the whole list.
import { api } from "../../api";

export type TaskKind = "agent" | "remind" | "health" | "workflow";

/** How a run ended, or that it is still going (api.md `TaskRun`). */
export type RunStatus = "running" | "ok" | "failed" | "missed" | "timeout" | "cancelled";

export type Schedule =
  | { type: "once"; at: string }
  | { type: "interval"; unit: "minute" | "hour" | "day" | "week" | "month"; n: number; at?: string; weekdays?: number[]; from?: string }
  | { type: "cron"; expr: string };

/** What a time that cannot simply start a run does (automations.md section 10). */
export interface Policy {
  missed: "skip" | "catch_up_one";
  overlap: "skip" | "queue_one";
  cooldownSec: number;
  cooldownFrom: "start" | "finish";
  failedCounts: boolean;
}

export const DEFAULT_POLICY: Policy = { missed: "skip", overlap: "skip", cooldownSec: 0, cooldownFrom: "start", failedCounts: true };

/** A time that did not (only) start a run. */
export interface Decision {
  at: string;
  slot: string;
  decision: "missed" | "overlap" | "cooldown" | "too_old" | "not_usable" | "refused" | "queued" | "caught_up"
    // of an event of a trigger (triggers.md section 5)
    | "filtered" | "daily_limit" | "duplicate" | "payload_mismatch" | "definition_changed" | "permission_wider" | "invalid_event" | "chain_limit";
  reason: string;
  /** How many times: of missed times one run stands for, or of the same decision about events (`key` is the last one's). */
  count?: number;
  run?: string;
  /** The key of the event, of a trigger's decision. */
  key?: string;
}

export interface TaskRun {
  /** When the run started; of a missed run, when it should have. */
  at: string;
  status: RunStatus;
  durationSec?: number;
  sessionId?: string;
  result?: string;
}

export interface Task {
  id: string;
  title: string;
  /** What KAgent should do, or the text of the reminder. */
  what: string;
  kind: TaskKind;
  /** Null: a to-do, run on demand. */
  schedule: Schedule | null;
  /** Where a reminder or a result goes: `desktop`, `session`, `telegram`. */
  deliver: string[];
  onApproval: "deny" | "wait";
  session: "new" | "reuse";
  timeoutMin: number;
  enabled: boolean;
  createdAt: string;
  nextRun: string | null;
  lastRun: string | null;
  lastStatus: RunStatus | null;
  lastResult: string | null;
  lastSession: string | null;
  /** The one session of a task with `session: reuse`. */
  sessionId: string | null;
  /** The last runs, oldest first. */
  runs: TaskRun[];
  /** Runs from before the history existed. */
  runsBefore?: number;
  /** A one-off that ran, or a to-do marked done. */
  done: boolean;
  /** The schedule in a few words, from the daemon. */
  scheduleText: string;
  /** A task KAgent keeps itself (`weekly_health`): it cannot be deleted. */
  builtin?: string;
  /** What a task of kind `workflow` starts (workflows.md section 12.4): `what` is its goal. */
  workflow?: { name: string; project: string };
  /** Left out when it is the default. */
  policy?: Policy;
  /** Left out when there are none. */
  decisions?: Decision[];
}

/** What adds a task, or changes one (then a field left out keeps its value). `what`
 * is required of a new task. */
export interface TaskInput {
  title?: string;
  what?: string;
  kind?: TaskKind;
  /** Words or cron; a schedule as the daemon stores it; null removes the schedule. */
  schedule?: string | Schedule | null;
  delayMinutes?: number;
  deliver?: string[];
  onApproval?: "deny" | "wait";
  session?: "new" | "reuse";
  timeoutMin?: number;
  enabled?: boolean;
  done?: boolean;
  policy?: Policy;
}

/** `GET /api/tasks/preview`: what a schedule text comes to. */
export interface SchedulePreview {
  schedule: Schedule | null;
  scheduleText: string;
  nextRun: string | null;
}

/** One of the three templates of the Tasks tab. Adding one gives a paused task. */
export interface TaskTemplate {
  id: string;
  title: string;
  what: string;
  kind: "agent";
  /** In words, as the owner could type it. */
  schedule: string;
  scheduleText: string;
}

const path = (id: string) => `/api/tasks/${encodeURIComponent(id)}`;

export const tasksApi = {
  /** A daemon that cannot answer gives an empty list. */
  list: async (): Promise<Task[]> => {
    const r = await api.get<{ tasks?: Task[] }>("/api/tasks");
    return Array.isArray(r?.tasks) ? r.tasks : [];
  },
  add: (input: TaskInput) => api.post<{ tasks: Task[] }>("/api/tasks", input),
  addTemplate: (id: string) => api.post<{ tasks: Task[] }>(`/api/tasks/templates/${encodeURIComponent(id)}`, {}),
  update: (id: string, patch: TaskInput) => api.put<{ tasks: Task[] }>(path(id), patch),
  remove: (id: string) => api.del<{ tasks: Task[] }>(path(id)),
  run: (id: string) => api.post<{ tasks: Task[] }>(`${path(id)}/run`, {}),
  runs: (id: string) => api.get<{ runs: TaskRun[] }>(`${path(id)}/runs`),
  cancel: (id: string) => api.post<{ cancelled: boolean }>(`${path(id)}/cancel`, {}),
  preview: (schedule: string) => api.get<SchedulePreview>(`/api/tasks/preview?schedule=${encodeURIComponent(schedule)}`),
  templates: async (): Promise<TaskTemplate[]> => {
    const r = await api.get<{ templates?: TaskTemplate[] }>("/api/tasks/templates");
    return Array.isArray(r?.templates) ? r.templates : [];
  },
};

/** A moment in words relative to now, with its clock time ("in 12 min (Tue 09:00)"). */
export function rel(iso?: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  const diff = (d.getTime() - Date.now()) / 60000;
  const abs = Math.abs(diff);
  const span = abs < 1 ? "now" : abs < 60 ? `${Math.round(abs)} min` : abs < 1440 ? `${Math.round(abs / 60)} h` : `${Math.round(abs / 1440)} d`;
  const when = span === "now" ? "now" : diff > 0 ? `in ${span}` : `${span} ago`;
  return `${when} (${d.toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit", day: "numeric", month: "short" })})`;
}

/** A moment as a short date and time. */
export function moment(iso: string): string {
  return new Date(iso).toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
