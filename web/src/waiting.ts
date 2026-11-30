// A turn that waits for its model (api.md section 21): from `turnStarted` to the first piece of the answer. A store of its own,
// like the stream: the seconds are counted by `WaitingLine`, not here, and a piece of the answer finds nothing to change.
import { useSyncExternalStore } from "react";

export interface Waiting {
  turnId: string;
  /** When the turn started, ms since the epoch. */
  since: number;
  /** The model reference asked, as far as the page knows (the daemon may walk a route). */
  model: string;
  /** The latest status line of the turn (the notice `turn:<id>:status`); "" until one came. */
  status: string;
}

let state: Record<string, Waiting> = {};
const listeners = new Set<() => void>();

function set(next: Record<string, Waiting>) {
  state = next;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

export function waitingOf(sessionId: string | null): Waiting | undefined {
  return sessionId ? state[sessionId] : undefined;
}

export function useWaiting(sessionId: string | null): Waiting | undefined {
  return useSyncExternalStore(subscribe, () => waitingOf(sessionId));
}

export function startWaiting(sessionId: string, turnId: string, model: string, now = Date.now()) {
  set({ ...state, [sessionId]: { turnId, since: now, model, status: "" } });
}

/** The first piece came, or the turn ended. Cheap when nothing waits: every streamed piece calls it. */
export function stopWaiting(sessionId: string) {
  if (!(sessionId in state)) return;
  const { [sessionId]: _gone, ...rest } = state;
  set(rest);
}

/** The status line of the waiting turn; a line of another turn is ignored. */
export function setWaitingStatus(sessionId: string, turnId: string, text: string) {
  const w = state[sessionId];
  if (!w || w.turnId !== turnId) return;
  set({ ...state, [sessionId]: { ...w, status: text } });
}
