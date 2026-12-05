// `useStore()` that re-renders a component only when a key it read has changed (ui-performance.md section 3.8).
// The store is replaced wholesale by `patch()`, so a component that holds the whole object was rendered by every change,
// also of keys it never reads. Here the component gets a proxy over the live store: a read of `s.alertsTick` records the key,
// and the component hears a change only if a recorded value (compared with `!==`) differs from the one it was rendered with.
// Keys are only ever added, never forgotten: a key read later (an event handler, a child that was handed `s`) is heard from then on.
import { useMemo, useRef, useSyncExternalStore } from "react";

export function useTracked<T extends object>(get: () => T, subscribe: (l: () => void) => () => void): T {
  const used = useRef<Set<PropertyKey>>(new Set());
  const seen = useRef<T>(get());
  const snap = useSyncExternalStore(subscribe, () => {
    const cur = get();
    if (cur === seen.current) return cur;
    for (const k of used.current) {
      if ((cur as Record<PropertyKey, unknown>)[k] !== (seen.current as Record<PropertyKey, unknown>)[k]) {
        seen.current = cur;
        return cur;
      }
    }
    return seen.current;
  });
  // A new proxy per rendered snapshot (code that puts the store in a dependency list still sees it change when a key it read did).
  return useMemo(
    () =>
      new Proxy(snap, {
        get(_t, key) {
          used.current.add(key);
          return Reflect.get(get(), key);
        },
        has(_t, key) {
          used.current.add(key);
          return Reflect.has(get(), key);
        },
        ownKeys() {
          for (const k of Reflect.ownKeys(get())) used.current.add(k);
          return Reflect.ownKeys(get());
        },
        getOwnPropertyDescriptor(_t, key) {
          used.current.add(key);
          return Reflect.getOwnPropertyDescriptor(get(), key);
        },
      }),
    [snap],
  );
}
