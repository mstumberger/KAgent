// "Today" (time-tracker.md section 9): the day's blocks with their durations, each opening to its activities. An activity is edited
// by deleting it, nothing else; the window titles are shown here, on the owner's own screen.
import { useEffect, useState } from "react";
import { events } from "../../events";
import { clock, deleteActivity, duration, readDay, type TrackedBlock } from "../../tracker";
import CardState from "../form/CardState";
import { EmptyState, GroupCard } from "../ui";
import { useLoad } from "../useLoad";

const label = (b: TrackedBlock) => (b.kind === "work" ? b.project || "work" : b.kind === "outside" ? "outside work" : "excluded");
const SOURCE: Record<string, string> = { branch: "from the branch", title: "from a window title", "in progress": "in progress in Tickets", chosen: "you chose it" };

function Block({ b, onDelete }: { b: TrackedBlock; onDelete: (id: number) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <li className="trk-block" data-kind={b.kind}>
      <button className="trk-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span>
          {clock(b.start)}-{clock(b.end)}
        </span>
        <span>{duration(b.seconds)}</span>
        <span className="trk-kind">
          {label(b)}
          {b.branch && b.kind === "work" ? ` on ${b.branch}` : ""}
        </span>
        <span className="trk-ticket" title={b.source ? SOURCE[b.source] ?? b.source : undefined}>
          {b.ticket || ""}
        </span>
      </button>
      {open && (
        <ul className="trk-acts">
          {b.activities.map((a) => (
            <li key={a.id} className="trk-act">
              <span>
                {clock(a.start)}-{clock(a.end)}
              </span>
              <span className="trk-title" title={a.title}>
                {a.kind === "work" ? [a.app, a.title].filter(Boolean).join(": ") : a.kind === "outside" ? "outside work (nothing kept)" : "excluded (nothing kept)"}
              </span>
              <button aria-label={`Delete activity ${a.id}`} onClick={() => onDelete(a.id)}>
                Delete
              </button>
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

export default function Today() {
  const [again, setAgain] = useState(0);
  const load = useLoad(() => readDay(), [again]);
  const day = load.data;
  const [error, setError] = useState("");
  useEffect(() => {
    const read = () => setAgain((n) => n + 1);
    const timer = setInterval(read, 30_000);
    const off = events.on((ev) => {
      if (ev.type === "trackerChanged") read();
    });
    return () => {
      clearInterval(timer);
      off();
    };
  }, []);
  const remove = (id: number) => {
    void deleteActivity(id).then(
      () => {
        setError("");
        load.reload();
      },
      (e) => setError(e instanceof Error ? e.message : String(e)),
    );
  };
  return (
    <GroupCard title="Today" description="What was recorded today, grouped into blocks of one project. Open a block to see its activities; an activity can be deleted, nothing else is edited.">
      {error && <p className="ui-inline-bad">{error}</p>}
      <CardState load={load}>
        {day && day.blocks.length === 0 && <EmptyState title="Nothing recorded today" hint="Time is recorded inside your work hours while the tracker is on and not paused." />}
        {day && day.blocks.length > 0 && (
          <>
            <p className="hint">Work today: {duration(day.workSeconds)}</p>
            <ul className="trk-blocks" aria-label="Today's blocks">
              {day.blocks.map((b) => (
                <Block key={`${b.start}-${b.kind}`} b={b} onDelete={remove} />
              ))}
            </ul>
          </>
        )}
      </CardState>
    </GroupCard>
  );
}
