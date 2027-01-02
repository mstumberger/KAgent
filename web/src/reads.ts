// Reads of the daemon whose answer never replaces newer state (api.md section 4). The daemon stores a change before it sends the event, so an answer
// holds every change from before its request, and may or may not hold the ones that arrived while it was on its way: those are put over it again.

interface Read<T> {
  key: string;
  /** What changed while the answer was on its way, in order. */
  since: ((value: T) => T)[];
}

/** The reads of one kind of state; `key` tells the things of that kind apart (a session id). */
export function orderedReads<T>() {
  /** The requests still on their way, oldest first. */
  let open: Read<T>[] = [];
  return {
    /** Read and `apply` the answer with the changes that arrived meanwhile; false when a later read was answered first, which holds them all. A failed
     * request throws and applies nothing, so an earlier answer still counts. */
    async read(key: string, get: () => Promise<T>, apply: (value: T) => void): Promise<boolean> {
      const mine: Read<T> = { key, since: [] };
      open.push(mine);
      try {
        const answer = await get();
        const at = open.indexOf(mine);
        if (at < 0) return false;
        open = open.filter((r, i) => i > at || r.key !== key);
        apply(mine.since.reduce<T>((value, change) => change(value), answer));
        return true;
      } finally {
        open = open.filter((r) => r !== mine);
      }
    },
    /** The state of `key` changed without a read: an event, or the answer of a change the owner made. */
    changed(key: string, change: (value: T) => T) {
      for (const r of open) if (r.key === key) r.since.push(change);
    },
  };
}
