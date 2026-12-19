// The "confirmation open" word of a confirmation that writes to Jira (time-tracker.md section 13.7.1, tickets.md section 16.8): while it is
// open the daemon's desktop tools refuse a click or a key whose window they cannot place. Confirm is enabled only once the daemon took the
// word. Each confirmation has its own id (closing it takes back only its own word). Said again every 60 s; the daemon holds a word 120 s, so
// `armed` lapses 110 s after the last answer (a restarted daemon forgot it) and Confirm waits again until the next one.
import { useEffect, useState } from "react";
import { confirmOpen } from "./api";

/** How long the daemon's last answer arms Confirm: under its 120 s, so the page never trusts a word the daemon may have dropped. */
export const ARMED_MS = 110_000;

/** Whether Confirm may be clicked: true only while a confirmation is open (`session` is not null) and after the daemon took the word for
 *  this one. Another `session` (the dialog switched to another action, or opened again) is another confirmation with its own id. */
export function useConfirmArmed(session: string | null, prefix: string): boolean {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (session === null) return;
    let live = true;
    let lapse: number | undefined;
    const id = `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
    const say = () =>
      confirmOpen(id, true).then(
        () => {
          if (!live) return;
          setArmed(true);
          window.clearTimeout(lapse);
          lapse = window.setTimeout(() => { if (live) setArmed(false); }, ARMED_MS);
        },
        () => { if (live) setArmed(false); },
      );
    void say();
    const every = window.setInterval(() => { void say(); }, 60_000);
    return () => {
      live = false;
      window.clearInterval(every);
      window.clearTimeout(lapse);
      setArmed(false);
      confirmOpen(id, false).catch(() => undefined);
    };
  }, [session, prefix]);
  return armed;
}
