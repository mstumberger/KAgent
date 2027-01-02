// What the Map keeps while the view is away (flow-canvas.md section 12): the places of its boxes and what can be undone.
import { useSyncExternalStore } from "react";
import type { Places } from "../../components/canvas/positions";
import { LIMIT } from "../../components/canvas/history";
import type { Command } from "./mapOps";

export interface MapState {
  /** null: not read yet. */
  places: Places | null;
  done: Command[];
  undone: Command[];
}

let state: MapState = { places: null, done: [], undone: [] };
const listeners = new Set<() => void>();
const subscribe = (f: () => void) => {
  listeners.add(f);
  return () => {
    listeners.delete(f);
  };
};

export const useMapState = () => useSyncExternalStore(subscribe, () => state);
export const mapState = () => state;

export function setMapState(patch: Partial<MapState>) {
  state = { ...state, ...patch };
  for (const f of listeners) f();
}

/** A change that was just made: it can be undone, and what was undone before it is gone. */
export const record = (c: Command) => setMapState({ done: [...state.done, c].slice(-LIMIT), undone: [] });

/** Undo or redo one step; when the daemon refuses, the history stays as it is. */
export async function step(back: boolean) {
  const c = back ? state.done[state.done.length - 1] : state.undone[state.undone.length - 1];
  if (!c) return;
  await (back ? c.undo() : c.redo());
  setMapState(back ? { done: state.done.slice(0, -1), undone: [...state.undone, c] } : { done: [...state.done, c], undone: state.undone.slice(0, -1) });
}
