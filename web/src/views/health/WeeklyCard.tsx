// The card "Weekly check" of the Health tab (docs/specs/health.md section 9.5): the switch, the day and hour, the thresholds, the last run and Run now.
import { useEffect, useRef, useState } from "react";
import { api, ApiError } from "../../api";
import Select from "../../settings/Select";
import { useStore } from "../../store";
import { clock } from "./api";

export interface Weekly {
  enabled: boolean;
  day: string;
  hour: number;
  crashesPerWeek: number;
  failedUnits: number;
  diskFreePercent: number;
  journalErrorsPerDay: number;
  cleanOwnTemp: boolean;
}
interface WeeklyTask {
  id: string;
  enabled: boolean;
  nextRun: string | null;
  lastRun: string | null;
  lastStatus: string | null;
  lastResult: string | null;
  running: boolean;
}
interface TrendItem {
  id: string;
  text: string;
  change: "new" | "worse" | "better" | "same" | "gone";
  since: number;
}
interface View {
  weekly: Weekly;
  task: WeeklyTask | null;
  trend?: TrendItem[];
}

const DAYS = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

const NUMBERS: { key: keyof Weekly; label: string; unit: string }[] = [
  { key: "crashesPerWeek", label: "Crashes of one program in 7 days", unit: "or more" },
  { key: "failedUnits", label: "Failed units", unit: "or more" },
  { key: "diskFreePercent", label: "A disk with less free than", unit: "%" },
  { key: "journalErrorsPerDay", label: "Error lines in the journal in 24 hours", unit: "or more" },
];

function when(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : `${d.toLocaleDateString([], { weekday: "long" })} ${clock(iso)}`;
}

export default function WeeklyCard() {
  const s = useStore();
  const [view, setView] = useState<View | null>(null);
  const [error, setError] = useState<{ key: string; text: string } | null>(null);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const alive = useRef(true);

  const load = async () => {
    try {
      const v = await api.get<View>("/api/health/weekly");
      if (alive.current) setView(v);
    } catch (e) {
      if (alive.current) setError({ key: "", text: e instanceof ApiError ? e.message : String(e) });
    }
  };
  useEffect(() => {
    alive.current = true;
    void load();
    return () => {
      alive.current = false;
    };
  }, [s.tasksTick]);

  /** One PUT with what changed; a refused value is shown under its field and the old value stays. */
  const save = async (key: keyof Weekly, value: unknown) => {
    setError(null);
    try {
      const v = await api.put<View>("/api/health/weekly", { [key]: value });
      if (alive.current) {
        setView(v);
        setDraft((d) => {
          const { [key]: _gone, ...rest } = d;
          return rest;
        });
      }
    } catch (e) {
      if (alive.current) {
        setError({ key, text: e instanceof ApiError ? e.message : String(e) });
        // The old value comes back in the field.
        setDraft((d) => {
          const { [key]: _gone, ...rest } = d;
          return rest;
        });
      }
    }
  };
  const runNow = async () => {
    setError(null);
    try {
      const v = await api.post<View>("/api/health/weekly/run");
      if (alive.current) setView(v);
    } catch (e) {
      if (alive.current) setError({ key: "run", text: e instanceof ApiError ? e.message : String(e) });
    }
  };

  if (!view) return error ? <div className="hc-error" role="alert">{error.text}</div> : null;
  const w = view.weekly;
  const trend = view.trend ?? [];
  const task = view.task;
  const running = task?.running === true || task?.lastStatus === "running";
  const err = (key: string) => error && error.key === key && <div className="hc-error wk-error" role="alert">{error.text}</div>;

  return (
    <section className="card hc-weekly" aria-label="Weekly check">
      <div className="hc-head">
        <h3>Weekly check</h3>
        <label className="wk-switch">
          <input type="checkbox" className="wk-enabled" checked={w.enabled} onChange={(e) => void save("enabled", e.target.checked)} /> Run every week
        </label>
      </div>
      <p className="hint">It reads the crash log, the failed units, the disks and the journal with no model, and tells you once when something is over its limit. It removes only KAgent's own temp files; every other fix stays your click.</p>
      <div className="wk-when">
        <Select className="wk-day" aria-label="Day" value={w.day} onChange={(e) => void save("day", e.target.value)}>
          {DAYS.map((d) => (
            <option key={d} value={d}>{cap(d)}</option>
          ))}
        </Select>
        <Select className="wk-hour" aria-label="Hour" value={w.hour} onChange={(e) => void save("hour", Number(e.target.value))}>
          {Array.from({ length: 24 }, (_, h) => (
            <option key={h} value={h}>{String(h).padStart(2, "0")}:00</option>
          ))}
        </Select>
        {w.enabled && task?.nextRun && <span className="hint wk-next">Next: {when(task.nextRun)}</span>}
      </div>
      {err("day")}
      {err("hour")}
      <div className="wk-numbers">
        {NUMBERS.map(({ key, label, unit }) => (
          <label key={key} className="wk-num-row">
            <span>{label}</span>
            <input
              type="number"
              className="wk-num"
              data-key={key}
              value={draft[key] ?? String(w[key])}
              onChange={(e) => setDraft({ ...draft, [key]: e.target.value })}
              onBlur={() => {
                if (draft[key] !== undefined && draft[key] !== String(w[key])) void save(key, Number(draft[key]));
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") (e.target as HTMLInputElement).blur();
              }}
            />
            <span className="hint">{unit}</span>
            {err(key)}
          </label>
        ))}
      </div>
      <label className="wk-clean-row">
        <input type="checkbox" className="wk-clean" checked={w.cleanOwnTemp} onChange={(e) => void save("cleanOwnTemp", e.target.checked)} /> Remove KAgent's own temp files older than a day
      </label>
      <div className="wk-last">
        {task?.lastRun ? (
          <span>
            Last run {when(task.lastRun)}: <b className="wk-status">{task.lastStatus}</b>
            {task.lastResult ? <span className="wk-result"> - {task.lastResult}</span> : null}
          </span>
        ) : (
          <span className="hint">Never run</span>
        )}
        <button className="wk-run" disabled={running} onClick={() => void runNow()}>
          {running ? "Running..." : "Run now"}
        </button>
      </div>
      {err("run")}
      <div className="wk-trend" aria-label="Trend">
        {trend.length === 0 ? (
          <span className="hint wk-trend-empty">No history yet</span>
        ) : (
          <ul>
            {trend.map((t) => (
              <li key={t.id} className={`wk-trend-item wk-${t.change}`} data-change={t.change}>
                {t.text}: <b>{t.change}</b> <span className="hint">since {new Date(t.since * 1000).toLocaleDateString()}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
