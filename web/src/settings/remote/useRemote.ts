// The view of `GET /api/remote`, read when the page opens and after every `remoteChanged`. Each read has a number: of two answers the
// later read wins, and a caller can tell whether the view it sees was asked for after something it did.
import { useCallback, useEffect, useRef, useState } from "react";
import { events } from "../../events";
import { reason, remoteApi, type RemoteView } from "./api";

export interface Read {
  view: RemoteView | null;
  /** The number of the read that brought `view`. */
  seq: number;
  /** Why the last read failed. */
  error: string | null;
}

export function useRemote() {
  const [read, setRead] = useState<Read>({ view: null, seq: 0, error: null });
  const started = useRef(0);
  /** Read again. Returns the number of this read. */
  const reload = useCallback(() => {
    const mine = ++started.current;
    remoteApi.view().then(
      (view) => {
        if (mine === started.current) setRead({ view, seq: mine, error: null });
      },
      (e: unknown) => {
        if (mine === started.current) setRead((r) => ({ ...r, error: reason(e) }));
      },
    );
    return mine;
  }, []);

  useEffect(() => {
    reload();
    const off = events.on((ev) => {
      if (ev.type === "remoteChanged") reload();
    });
    return () => {
      off();
    };
  }, [reload]);

  return { ...read, reload };
}
