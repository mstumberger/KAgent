// A long job: its name, a bar, how much of how much, and pause, resume and cancel (ui-settings.md section 4).
// An unknown total shows no percentage, only what was done.
import "./parts.css";

export interface ProgressRowProps {
  name: string;
  /** The tooltip of the name; the name itself without one. */
  title?: string;
  done: number;
  total: number | null;
  format: (value: number) => string;
  state: "running" | "paused" | "failed" | "done";
  note?: string;
  onPause?: () => void;
  onResume?: () => void;
  onCancel?: () => void;
  busy?: boolean;
}

const WORDS = { running: "", paused: "Paused", failed: "Failed", done: "Done" };

export default function ProgressRow({ name, title, done, total, format, state, note, onPause, onResume, onCancel, busy }: ProgressRowProps) {
  const known = total !== null && total > 0;
  const pct = known ? Math.min(100, Math.max(0, Math.round((done / total) * 100))) : 0;
  const amount = known ? `${format(done)} of ${format(total)}` : `${format(done)} so far`;
  const action = (label: string, run: (() => void) | undefined, shown: boolean) =>
    run && shown ? (
      <button type="button" disabled={busy} aria-label={`${label} ${name}`} onClick={run}>
        {label}
      </button>
    ) : null;
  return (
    <div className={`ui-progress ui-progress-${state}`}>
      <div className="ui-progress-line">
        <span className="ui-item-name" title={title ?? name}>
          {name}
        </span>
        <span className="ui-item-space" />
        {action("Pause", onPause, state === "running")}
        {action("Resume", onResume, state === "paused" || state === "failed")}
        {action("Cancel", onCancel, state !== "done")}
      </div>
      <div
        className={`ui-bar${known ? "" : " unknown"}`}
        role="progressbar"
        aria-label={name}
        aria-valuemin={0}
        aria-valuemax={known ? total : undefined}
        aria-valuenow={known ? Math.min(done, total) : undefined}
        aria-valuetext={amount}
      >
        {known && <i style={{ width: `${pct}%` }} />}
      </div>
      <div className="ui-bar-meta">
        {WORDS[state] && <span className="ui-bar-state">{WORDS[state]}</span>}
        <span>{amount}</span>
        {known && <span>{pct} %</span>}
        {note && <span>{note}</span>}
      </div>
    </div>
  );
}
