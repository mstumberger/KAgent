// The answer being written, and the thinking behind it, of each session: a store of its own. A streamed piece is not a
// `patch()` of the main store, so the 58 `useStore()` callers (the sidebar, the title bar, the work panel, the toasts,
// every message of the conversation) do not hear it; only the bubble of the answer subscribes (ui-performance.md section 3.1).
import { useSyncExternalStore } from "react";

interface StreamState {
  text: Record<string, string>;
  reasoning: Record<string, string>;
}

let state: StreamState = { text: {}, reasoning: {} };
const listeners = new Set<() => void>();

function set(next: StreamState) {
  state = next;
  listeners.forEach((l) => l());
}

export function subscribeStream(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** The text of the answer being written in `sessionId`; "" when none. */
export function streamText(sessionId: string): string {
  return state.text[sessionId] ?? "";
}

export function streamReasoning(sessionId: string): string {
  return state.reasoning[sessionId] ?? "";
}

export function appendText(sessionId: string, text: string) {
  set({ ...state, text: { ...state.text, [sessionId]: streamText(sessionId) + text } });
}

export function appendReasoning(sessionId: string, text: string) {
  set({ ...state, reasoning: { ...state.reasoning, [sessionId]: streamReasoning(sessionId) + text } });
}

/** The answer of `sessionId` is stored (a message was appended): its text starts again. */
export function clearText(sessionId: string) {
  if (streamText(sessionId) !== "") set({ ...state, text: { ...state.text, [sessionId]: "" } });
}

/** The turn of `sessionId` ended: no text and no thinking. */
export function clearStream(sessionId: string) {
  if (streamText(sessionId) === "" && streamReasoning(sessionId) === "") return;
  set({ text: { ...state.text, [sessionId]: "" }, reasoning: { ...state.reasoning, [sessionId]: "" } });
}

export function useStreamText(sessionId: string | null): string {
  return useSyncExternalStore(subscribeStream, () => (sessionId ? streamText(sessionId) : ""));
}

export function useStreamReasoning(sessionId: string | null): string {
  return useSyncExternalStore(subscribeStream, () => (sessionId ? streamReasoning(sessionId) : ""));
}
