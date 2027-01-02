// The time tracker as the daemon reports it (time-tracker.md sections 8 and 9). The title bar chip reads `current` and nothing else:
// the page has no way to hide it while the tracker records. The status has no window title and no detail of what is open.
import { useSyncExternalStore } from "react";
import { api } from "./api";
import { getStore } from "./store";

export type TrackerState = "off" | "paused" | "outsideHours" | "locked" | "idle" | "noWindow" | "recording" | "unavailable";

export interface TrackerView {
  enabled: boolean;
  state: TrackerState;
  /** Why a session cannot be read (state `unavailable`). */
  reason: string | null;
  /** Unix seconds; "resumed" = until the owner resumes. */
  pausedUntil: number | "resumed" | null;
  /** Started by hand: recorded outside the work hours until midnight. */
  byHand: boolean;
  support: { reader: "x11" | "gnomeWayland" | "none"; note: string | null };
  /** The ticket the time goes to now, and since when (K2). */
  currentTicket?: { key: string; since: number } | null;
  /** The switching question that waits for an answer (K2). */
  question?: { id: string; ticket: string; text: string } | null;
}

export interface TrackedActivity {
  id: number;
  start: number;
  end: number;
  kind: "work" | "outside" | "excluded";
  app: string;
  title: string;
  project: string;
  folder: string;
  branch: string;
}

export interface TrackedBlock {
  start: number;
  end: number;
  seconds: number;
  kind: "work" | "outside" | "excluded";
  project: string;
  folder: string;
  branch: string;
  /** The ticket of the block and why (K2): `branch`, `title`, `in progress`, `chosen`; empty when none. */
  ticket?: string;
  source?: string;
  activities: TrackedActivity[];
}

export interface TrackerDay {
  date: string;
  blocks: TrackedBlock[];
  workSeconds: number;
}

let current: TrackerView | null = null;
const listeners = new Set<() => void>();

// An older answer never replaces a newer one (time-tracker.md section 9). Every request takes a number when it starts, a Pause or Resume too, and an
// answer older than the newest one applied is dropped. A failed request applies nothing, so an answer before it still counts. A read that
// overlaps a Pause may hold the state from before it: the daemon sends `trackerChanged` after the change, and that read is newer than both.
let started = 0;
let applied = 0;

function apply(request: number, view: TrackerView | null) {
  if (request < applied) return;
  applied = request;
  if (view === current) return;
  current = view;
  listeners.forEach((l) => l());
}

/** The status, from `GET /api/tracker`: at the start, on `trackerChanged` and from time to time in case an event was missed. */
export async function refreshTracker() {
  const request = ++started;
  // Off in the settings: nothing to ask, and the chip is gone, also for an answer that is still on its way.
  if (!getStore().state?.settings?.tracker?.enabled) {
    apply(request, null);
    return;
  }
  try {
    apply(request, await api.get<TrackerView>("/api/tracker"));
  } catch {
    // The daemon is not there: the chip stays as the last answer left it.
  }
}

export function useTracker(): TrackerView | null {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
    () => current,
  );
}

async function post(path: string, body?: unknown) {
  const request = ++started;
  try {
    apply(request, await api.post<TrackerView>(path, body ?? {}));
  } catch {
    await refreshTracker();
  }
}

/** Pause for `minutes`, or until resumed. */
export const pauseTracker = (minutes?: number) => post("/api/tracker/pause", minutes ? { minutes } : {});
export const resumeTracker = () => post("/api/tracker/resume");
export const recordNow = () => post("/api/tracker/record-now");

/** "Forget the last N minutes": how many activities went. */
export async function forgetMinutes(minutes: number): Promise<{ deleted: number; cut: number }> {
  return api.post("/api/tracker/forget", { minutes });
}

export const readDay = (date?: string) => api.get<TrackerDay>(`/api/tracker/today${date ? `?date=${date}` : ""}`);
export const deleteActivity = (id: number) => api.del(`/api/tracker/activities/${id}`);
export const deleteEverything = () => api.del("/api/tracker/activities?confirm=true");

/** The states in which the chip shows: the tracker is on and the owner is, or may be, being recorded. */
export function shows(v: TrackerView | null): v is TrackerView {
  return !!v && v.enabled && ["recording", "paused", "locked", "idle", "noWindow"].includes(v.state);
}

/** `1 h 05 min`, `12 min`, `45 s`. */
export function duration(seconds: number): string {
  const m = Math.floor(seconds / 60);
  if (m >= 60) return `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min`;
  return m > 0 ? `${m} min` : `${Math.max(0, Math.round(seconds))} s`;
}

export const clock = (unix: number) => new Date(unix * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });

/** One source of evidence (time-tracker.md section 11): its switch, and how its last run ended. `count` is null unless the run read its source. */
export interface EvidenceCollector {
  name: "git" | "shell" | "ide" | "browser" | "agents" | "huddles" | "gh" | "microphone";
  reads: string;
  on: boolean;
  status: "off" | "ok" | "notAvailable" | "error" | "notRun";
  note: string;
  at: number | null;
  count: number | null;
  truncated: boolean;
}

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

export interface EvidenceDay {
  date: string;
  collectors: EvidenceCollector[];
  blocks: { start: number; end: number; project: string; folder: string; ticket: string | null; items: EvidenceItem[] }[];
  unplaced: EvidenceItem[];
}

export const readEvidence = (date?: string) => api.get<EvidenceDay>(`/api/time/evidence${date ? `?date=${date}` : ""}`);
export const collectEvidence = (date?: string) => api.post<EvidenceDay>("/api/time/evidence/collect", date ? { date } : {});
