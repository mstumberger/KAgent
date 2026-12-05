// The progress of a system update or upgrade (priv-ops.md section 6.5, api.md section 29): the
// package manager's lines as the daemon sends them (`toolProgress`), per conversation. The text
// is the package manager's: untrusted, rendered as text only.
import { useSyncExternalStore } from "react";
import { api } from "./api";

export interface RootRun {
  sessionId: string;
  callId: string;
  /** The last lines, newest last. */
  lines: string[];
  phase: string;
  stoppable: boolean;
}

const KEEP = 8;
let runs: Record<string, RootRun> = {};
const subs = new Set<() => void>();

export function onToolProgress(ev: { sessionId: string; callId: string; text: string; phase: string; stoppable: boolean }) {
  const old = runs[ev.sessionId];
  const lines = old && old.callId === ev.callId ? old.lines : [];
  runs = { ...runs, [ev.sessionId]: { sessionId: ev.sessionId, callId: ev.callId, lines: [...lines, ev.text].slice(-KEEP), phase: ev.phase, stoppable: ev.stoppable && ev.phase !== "done" } };
  subs.forEach((f) => f());
}

export function dismissRootRun(sessionId: string) {
  const { [sessionId]: _gone, ...rest } = runs;
  runs = rest;
  subs.forEach((f) => f());
}

export function useRootRun(sessionId: string | null): RootRun | undefined {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => (sessionId ? runs[sessionId] : undefined),
  );
}

/** The owner's Stop: the helper stops only while nothing is being installed. */
export async function stopRootRun(): Promise<string> {
  const r = await api.post<{ ok: boolean; message: string }>("/api/package/stop", {});
  return r.message;
}
