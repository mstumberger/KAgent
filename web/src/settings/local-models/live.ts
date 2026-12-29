// What the hooks of the local models pages share (ui-settings.md section 30): an event handler that stays current, a copy of
// a read that an event can change, the offload switch (two pages judge what fits with it), and "a download left the list".
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { events } from "../../events";
import { downloadsApi } from "./library-api";

type Heard = Parameters<Parameters<typeof events.on>[0]>[0];

/** Listens to the daemon's events while the page is open. */
export function useEvent(handle: (ev: Heard) => void): void {
  const latest = useRef(handle);
  useEffect(() => {
    latest.current = handle;
  });
  useEffect(() => {
    const off = events.on((ev) => latest.current(ev));
    return () => {
      off();
    };
  }, []);
}

/** A read as shown: what was read, with what an event said since. The next read takes its place. */
export function useShown<T>(data: T | null): [T | null, (next: (value: T) => T) => void] {
  const [state, setState] = useState<{ read: T | null; value: T | null }>({ read: null, value: null });
  if (data && state.read !== data) setState({ read: data, value: data });
  const patch = useCallback((next: (value: T) => T) => {
    setState((s) => (s.value ? { ...s, value: next(s.value) } : s));
  }, []);
  return [state.value, patch];
}

let offload = false;
const watchers = new Set<() => void>();

function watch(changed: () => void) {
  watchers.add(changed);
  return () => {
    watchers.delete(changed);
  };
}

export function setOffload(on: boolean): void {
  offload = on;
  watchers.forEach((w) => w());
}

/** "Offload to RAM": kept while the window is open. */
export const useOffload = (): boolean => useSyncExternalStore(watch, () => offload);

/** Calls `ended` when a download left the list: it is a file in the library now, or it was cancelled. */
export function useDownloadsEnded(ended: () => void): void {
  const ids = useRef<string[]>([]);
  useEffect(() => {
    void downloadsApi.list().then(
      (list) => {
        ids.current = list.map((d) => d.id);
      },
      () => undefined,
    );
  }, []);
  useEvent((ev) => {
    if (ev.type !== "modelDownloadsChanged") return;
    const next = ev.downloads.map((d) => d.id);
    const gone = ids.current.some((id) => !next.includes(id));
    ids.current = next;
    if (gone) ended();
  });
}
