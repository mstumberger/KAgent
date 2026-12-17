// "Time today: 1 h 05 min" on a ticket's detail pane (time-tracker.md section 9): what the time tracker put on this ticket today. Nothing is
// asked, and nothing is shown, while the tracker is off.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { useStore } from "../../store";
import { duration } from "../../tracker";

export default function TimeToday({ ticketKey }: { ticketKey: string }) {
  const on = useStore().state?.settings?.tracker?.enabled ?? false;
  const [seconds, setSeconds] = useState<number | null>(null);
  useEffect(() => {
    if (!on) return;
    let live = true;
    const read = () => {
      api.get<{ seconds: number }>(`/api/tracker/ticket/${encodeURIComponent(ticketKey)}`).then(
        (r) => {
          if (live) setSeconds(r.seconds);
        },
        () => {
          // Not a key of the tracker, or the daemon is away: no line.
        },
      );
    };
    read();
    const again = setInterval(read, 60_000);
    return () => {
      live = false;
      clearInterval(again);
    };
  }, [on, ticketKey]);
  if (!on || seconds === null || seconds <= 0) return null;
  return (
    <div className="tk-field" data-testid="time-today">
      <span>Time today</span>
      <span>{duration(seconds)}</span>
    </div>
  );
}
