// The routes of the Time view (time-tracker.md section 12.6).
import { ApiError, api } from "../../api";
import type { TrackedBlock } from "../../tracker";
import type { Row } from "./model";

export interface EvidenceItem {
  id: number;
  source: string;
  kind: string;
  start: number;
  end: number;
  title: string;
  detail: string;
  folder: string;
}

export type DayBlock = TrackedBlock & { notWork?: boolean; items?: EvidenceItem[]; roundedSeconds?: number };

export interface DayBody {
  date: string;
  folder: { set: boolean; path: string };
  version: string;
  exists: boolean;
  rows: Row[];
  blocks: DayBlock[];
  unplaced: EvidenceItem[];
  recordedSeconds: number;
  plannedSeconds: number;
  loggedInFileSeconds: number;
  targetSeconds: number;
  slotMin: number;
  workDay: boolean;
  trackerOn: boolean;
  /** Logging to Jira by the owner's click is on (time-tracker.md section 13.1). */
  logging: boolean;
  dayCapSeconds: number;
}

export interface MonthDay {
  date: string;
  recordedSeconds: number;
  plannedSeconds: number;
  loggedInFileSeconds: number;
  rows: number;
  unloggedRows: number;
  workDay: boolean;
}

export interface MonthBody {
  month: string;
  folder: { set: boolean; path: string };
  days: MonthDay[];
  totals: { recordedSeconds: number; plannedSeconds: number; loggedInFileSeconds: number; unloggedRows: number; targetSeconds: number };
  slotMin: number;
  targetSeconds: number;
}

export interface JiraWorklog {
  id: string;
  issue: string;
  title: string;
  start: number;
  seconds: number;
  comment: string;
}

export interface JiraIssue {
  key: string;
  title: string;
  status: string;
}

export interface JiraView {
  backend: { chosen: "mcp" | "acli" | "rest" | null; why: string; available: { mcp: boolean; acli: boolean; rest: boolean }; setting: string };
  kind: "cloud" | "server";
  address: string;
  email: string;
  mcpServer: string;
  hasCredential: boolean;
  /** Where a write goes, in words; empty when nothing is connected (section 13.4). */
  site: string;
  state: string;
  lastTest: { ok: boolean; state: string; message: string; at: number } | null;
}

export const readDay = (date: string) => api.get<DayBody>(`/api/time/day?date=${date}`);
export const saveDay = (date: string, version: string, rows: Row[]) => api.put<DayBody>("/api/time/day", { date, version, rows });
export const readMonth = (month: string) => api.get<MonthBody>(`/api/time/month?month=${month}`);
export const readJiraView = () => api.get<JiraView>("/api/time/jira");
export const searchIssues = (q: string) => api.get<{ issues: JiraIssue[] }>(`/api/time/jira/search?q=${encodeURIComponent(q)}`);

/** What Jira has for a day or a month: the owner's worklogs, or the state in words (`code`: `jira_not_configured`, `jira_refused`, ...). */
export type JiraRead = { ok: true; worklogs: JiraWorklog[]; backend: string } | { ok: false; code: string; message: string };

export async function jiraWorklogs(query: string): Promise<JiraRead> {
  try {
    const r = await api.get<{ worklogs: JiraWorklog[]; backend: string }>(`/api/time/jira/worklogs?${query}`);
    return { ok: true, worklogs: r.worklogs, backend: r.backend };
  } catch (e) {
    if (e instanceof ApiError) return { ok: false, code: e.code, message: e.message };
    return { ok: false, code: "unknown", message: e instanceof Error ? e.message : String(e) };
  }
}

export const isConflict = (e: unknown) => e instanceof ApiError && e.status === 409;
export const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** One confirmed row of a log, update or delete (time-tracker.md section 13.3): its place in the file and the values the owner read. */
export interface LogRow {
  index: number;
  issue: string;
  start: string;
  end: string;
  comment: string;
  worklogId?: string;
}

export type LogAction = "log" | "update" | "delete";

export interface LogResult {
  index: number;
  state: "logged" | "found" | "updated" | "deleted" | "failed" | "notTried";
  worklogId?: string;
  message?: string;
}

/** The owner's click: one request for one day. */
export const logDay = (date: string, body: { action: LogAction; version: string; site: string; overCap: boolean; seenTotalSeconds: number; rows: LogRow[] }) =>
  api.post<{ results: LogResult[]; day: DayBody }>(`/api/time/day/${date}/log`, body);

/** The confirmation of the review is open (or closed): the desktop tools refuse a click they cannot place while it is (section 13.7.1). */
export const confirmOpen = (id: string, open: boolean) => api.post<{ open: boolean; seconds: number }>("/api/time/review/confirm", { id, open });
