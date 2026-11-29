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

// Pieces wait in a buffer and are applied by one `requestAnimationFrame` (ui-performance.md section 3.2). Where frames stop (a
// hidden tab) a timer applies them instead, and `flushStream()` applies them first at every event that reads the text, so the text
// is the concatenation of the pieces, in order, however the frames fell.
export const FALLBACK_MS = 100;
const waiting = { text: new Map<string, string>(), reasoning: new Map<string, string>() };
let frame = 0;
let timer: ReturnType<typeof setTimeout> | 0 = 0;

/** Apply what waits, in one update. */
export function flushStream() {
  if (frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
  if (timer) clearTimeout(timer);
  frame = 0;
  timer = 0;
  if (waiting.text.size === 0 && waiting.reasoning.size === 0) return;
  const text = { ...state.text };
  const reasoning = { ...state.reasoning };
  waiting.text.forEach((t, id) => (text[id] = (text[id] ?? "") + t));
  waiting.reasoning.forEach((t, id) => (reasoning[id] = (reasoning[id] ?? "") + t));
  waiting.text.clear();
  waiting.reasoning.clear();
  set({ text, reasoning });
}

function schedule() {
  if (frame || timer) return;
  if (typeof requestAnimationFrame === "function") frame = requestAnimationFrame(flushStream);
  timer = setTimeout(flushStream, FALLBACK_MS);
}

/** A piece of the answer of `sessionId`; shown in the next frame. */
export function appendText(sessionId: string, text: string) {
  waiting.text.set(sessionId, (waiting.text.get(sessionId) ?? "") + text);
  schedule();
}

export function appendReasoning(sessionId: string, text: string) {
  waiting.reasoning.set(sessionId, (waiting.reasoning.get(sessionId) ?? "") + text);
  schedule();
}

/** The answer of `sessionId` is stored (a message was appended): its text starts again. */
export function clearText(sessionId: string) {
  flushStream();
  if (streamText(sessionId) !== "") set({ ...state, text: { ...state.text, [sessionId]: "" } });
}

/** The turn of `sessionId` ended: no text and no thinking. */
export function clearStream(sessionId: string) {
  flushStream();
  if (streamText(sessionId) === "" && streamReasoning(sessionId) === "") return;
  set({ text: { ...state.text, [sessionId]: "" }, reasoning: { ...state.reasoning, [sessionId]: "" } });
}

export function useStreamText(sessionId: string | null): string {
  return useSyncExternalStore(subscribeStream, () => (sessionId ? streamText(sessionId) : ""));
}

export function useStreamReasoning(sessionId: string | null): string {
  return useSyncExternalStore(subscribeStream, () => (sessionId ? streamReasoning(sessionId) : ""));
}
