// The drafts of the workflow tabs (flow-canvas.md section 11): what was drawn and not saved, with its undo history. They live here,
// outside the view, so leaving the view loses nothing; reloading or closing the window asks first.
import { useSyncExternalStore } from "react";
import { begin, type History } from "../../components/canvas/history";
import type { Places } from "../../components/canvas/positions";
import type { Definition } from "../../settings/workflows/api";

export interface Snapshot {
  def: Definition;
  places: Places;
}
export interface Draft {
  /** The definition as the daemon has it. */
  saved: Definition;
  history: History<Snapshot>;
}

const drafts = new Map<string, Draft>();
const listeners = new Set<() => void>();
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

export const isDirty = (d: Draft | undefined) => !!d && !same(d.saved, d.history.present.def);

function tell() {
  for (const f of listeners) f();
}
const subscribe = (f: () => void) => {
  listeners.add(f);
  return () => {
    listeners.delete(f);
  };
};

const dirtyNames = () => [...drafts].filter(([, d]) => isDirty(d)).map(([name]) => name).join(" ");

export const useDraft = (name: string) => useSyncExternalStore(subscribe, () => drafts.get(name));
/** The names with unsaved changes, joined by a space (a value that stays the same while nothing changes). */
export const useDirty = () => useSyncExternalStore(subscribe, dirtyNames);

export function setDraft(name: string, d: Draft) {
  drafts.set(name, d);
  tell();
}

export function dropDraft(name: string) {
  if (drafts.delete(name)) tell();
}

/** What the daemon answers now: a draft without changes follows it, one with changes keeps them. */
export function adopt(name: string, saved: Definition, places: Places) {
  const old = drafts.get(name);
  if (old && isDirty(old)) {
    if (!same(old.saved, saved)) setDraft(name, { ...old, saved });
    return;
  }
  if (old && same(old.saved, saved)) return;
  setDraft(name, { saved, history: begin({ def: saved, places }) });
}

if (typeof window !== "undefined") {
  window.addEventListener("beforeunload", (e) => {
    if (dirtyNames()) e.preventDefault();
  });
}
