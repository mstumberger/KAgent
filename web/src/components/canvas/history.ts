// Our own undo and redo (flow-canvas.md section 9): snapshots, at most LIMIT of them. Pure; the library has none.
export interface History<T> { past: T[]; present: T; future: T[] }

export const LIMIT = 100;

export const begin = <T>(present: T): History<T> => ({ past: [], present, future: [] });
export const canUndo = <T>(h: History<T>) => h.past.length > 0;
export const canRedo = <T>(h: History<T>) => h.future.length > 0;

/** A change the owner made: it can be undone, and what was undone before it is gone. The same snapshot is no change. */
export function push<T>(h: History<T>, next: T): History<T> {
  if (JSON.stringify(next) === JSON.stringify(h.present)) return h;
  return { past: [...h.past, h.present].slice(-LIMIT), present: next, future: [] };
}

export function undo<T>(h: History<T>): History<T> {
  if (!canUndo(h)) return h;
  return { past: h.past.slice(0, -1), present: h.past[h.past.length - 1], future: [h.present, ...h.future] };
}

export function redo<T>(h: History<T>): History<T> {
  if (!canRedo(h)) return h;
  return { past: [...h.past, h.present], present: h.future[0], future: h.future.slice(1) };
}
