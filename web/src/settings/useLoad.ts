// A value from a route (ui-settings.md section 27, R13). An answer of an older read is ignored, and the old data stays
// while it is read again.
import { useEffect, useRef, useState } from "react";

export function useLoad<T>(read: () => Promise<T>, deps: unknown[]): { data: T | null; error: string; loading: boolean; reload: () => void } {
  const [state, setState] = useState<{ data: T | null; error: string; loading: boolean }>({ data: null, error: "", loading: true });
  const [again, setAgain] = useState(0);
  const latest = useRef(read);
  useEffect(() => {
    latest.current = read;
  });

  useEffect(() => {
    let gone = false;
    setState((s) => ({ ...s, loading: true }));
    latest.current().then(
      (data) => {
        if (!gone) setState({ data, error: "", loading: false });
      },
      (e: unknown) => {
        if (!gone) setState((s) => ({ data: s.data, error: e instanceof Error ? e.message : String(e), loading: false }));
      },
    );
    return () => {
      gone = true;
    };
  }, [...deps, again]);

  return { ...state, reload: () => setAgain((n) => n + 1) };
}
