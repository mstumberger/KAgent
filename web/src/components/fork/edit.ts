// The state of "Fork from here" and "Edit" (fork.md section 4): a request for the name dialog, and the message being edited.
// Module state with subscribers, as the other small stores of the window; no React here but the hooks at the end.
import { useSyncExternalStore } from "react";

/** The name dialog is open for this fork. `edit` and `text` are set for an edit: the text is sent in the new conversation. */
export interface ForkRequest {
  session: string;
  index: number;
  proposal: string;
  edit: boolean;
  text: string;
}

/** The composer holds the text of the message at `index` of `session`. */
export interface Editing {
  session: string;
  index: number;
}

let request: ForkRequest | null = null;
let editing: Editing | null = null;
const listeners = new Set<() => void>();

function emit() {
  listeners.forEach((l) => l());
}
function subscribe(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

export function askName(next: ForkRequest | null) {
  request = next;
  emit();
}

/** The composer takes the text of an owner's message and shows "Editing a message". */
export function startEdit(session: string, index: number, text: string) {
  editing = { session, index };
  emit();
  window.dispatchEvent(new CustomEvent("kagent-composer", { detail: text }));
}

export function stopEdit() {
  if (!editing) return;
  editing = null;
  emit();
}

export function useForkRequest(): ForkRequest | null {
  return useSyncExternalStore(subscribe, () => request);
}

export function useEditing(): Editing | null {
  return useSyncExternalStore(subscribe, () => editing);
}

/** The first `n` words of a text on one line, at most 120 characters: the proposal for the name of an edit. */
export function firstWords(text: string, n = 6): string {
  const words = text.split(/\s+/).filter(Boolean).slice(0, n).join(" ");
  return words.length > 120 ? words.slice(0, 120).trimEnd() : words;
}

/** The proposal for the name of a fork: "<title> (fork)", cut so the whole stays within 120 characters. */
export function forkName(title: string): string {
  const suffix = " (fork)";
  const base = (title || "New session").trim();
  return `${base.length > 120 - suffix.length ? base.slice(0, 120 - suffix.length).trimEnd() : base}${suffix}`;
}

/** What the composer asks when Send is pressed while a message is being edited: the name dialog, with the first words of the new text. */
export function askEditName(session: string, index: number, text: string) {
  askName({ session, index, proposal: firstWords(text), edit: true, text });
}
