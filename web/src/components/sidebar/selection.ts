// The selection of the conversation list (shell.md section 5.1): which rows are selected, the anchor a Shift range starts from, and the
// order the list draws its rows in. A range is made from that order, never from the DOM, so a row that is not drawn is still inside it.
// A store of its own (not the page's): only the list, its rows and its bar listen, so a click here renders nothing else.
import { useSyncExternalStore } from "react";

interface State {
  /** In the order of the list. */
  ids: string[];
  anchor: string | null;
}

let state: State = { ids: [], anchor: null };
/** The ids of the rows the list draws, top to bottom (open sections only; set by `SessionList`). */
let order: string[] = [];
const listeners = new Set<() => void>();

function set(next: State) {
  state = next;
  listeners.forEach((l) => l());
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};

export const useSelection = () => useSyncExternalStore(subscribe, () => state);
export const selectedIds = () => state.ids;
export const listOrder = () => order;

/** The list drew these rows: ranges follow this order. */
export function setOrder(ids: string[]) {
  order = ids;
}

const inOrder = (ids: Iterable<string>) => {
  const want = new Set(ids);
  return order.filter((id) => want.has(id));
};

/** Ctrl or Cmd plus click, Space: one row in or out; it becomes the anchor. */
export function toggle(id: string) {
  const has = state.ids.includes(id);
  set({
    ids: has ? state.ids.filter((x) => x !== id) : inOrder([...state.ids, id]),
    anchor: id,
  });
}

/** The rows from the anchor to `id` (the anchor, or the first selected row, or `id` alone when there is none). The anchor stays. */
export function rangeTo(id: string) {
  const from = state.anchor && order.includes(state.anchor) ? state.anchor : (state.ids[0] ?? id);
  const a = order.indexOf(from);
  const b = order.indexOf(id);
  if (a < 0 || b < 0) return set({ ids: [id], anchor: id });
  set({ ids: order.slice(Math.min(a, b), Math.max(a, b) + 1), anchor: from });
}

export function clear() {
  if (state.ids.length || state.anchor) set({ ids: [], anchor: null });
}

/** Take rows out of the selection (they were acted on, or they are gone). */
export function drop(ids: Iterable<string>) {
  const gone = new Set(ids);
  const left = state.ids.filter((x) => !gone.has(x));
  if (left.length !== state.ids.length)
    set({
      ids: left,
      anchor: state.anchor && left.includes(state.anchor) ? state.anchor : (left[0] ?? null),
    });
}

/** The rows that exist: a deleted or hidden one leaves the selection. */
export function prune(existing: Set<string>) {
  drop(state.ids.filter((x) => !existing.has(x)));
}

/** Shift plus an arrow: the selection grows from the anchor (the row the arrows started on, when nothing was selected) to `to`. */
export function extend(from: string, to: string) {
  if (!state.anchor || state.ids.length === 0) set({ ids: [from], anchor: from });
  rangeTo(to);
}
