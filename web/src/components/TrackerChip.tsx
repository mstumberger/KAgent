// The chip of the time tracker (time-tracker.md section 9, P14): a clock and "tracking" while it records, "paused" while it is paused.
// A click opens Pause (15, 30, 60 minutes, or until resumed), Resume and "Forget the last 15 minutes". It shows whenever the daemon says
// the tracker is on: nothing here can hide it, and it has no close button.
import { useEffect, useRef, useState } from "react";
import Icon from "./Icon";
import { forgetMinutes, pauseTracker, refreshTracker, resumeTracker, shows, useTracker } from "../tracker";
import { notify } from "./toasts";
import { setSection, showView } from "../store";
import { useOverlay } from "../router/overlays";
import "./tracker.css";

/** The page reads the daemon again this often, so a missed event cannot leave a chip behind or hide a recording. */
const REREAD_MS = 30_000;

export default function TrackerChip({ compact = false }: { compact?: boolean }) {
  const v = useTracker();
  const [open, setOpen] = useState(false);
  useOverlay(open, () => setOpen(false));
  const box = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const reread = setInterval(() => void refreshTracker(), REREAD_MS);
    return () => clearInterval(reread);
  }, []);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", esc);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("keydown", esc);
    };
  }, [open]);

  if (!shows(v)) return null;
  const paused = v.state === "paused";
  const ticket = v.currentTicket?.key;
  const label = paused ? "paused" : "tracking";
  const until = typeof v.pausedUntil === "number" ? new Date(v.pausedUntil * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false }) : null;
  const act = (run: () => Promise<unknown>) => () => {
    setOpen(false);
    void run();
  };
  return (
    <span ref={box} className={`tracker-chip${paused ? " paused" : ""}${compact ? " compact" : ""}`} data-state={paused ? "paused" : "tracking"}>
      <button
        className="tracker-btn"
        title={paused ? "Time tracking is paused" : "KAgent is tracking your time"}
        aria-label={`Time tracker: ${paused ? "paused" : "tracking time"}${ticket ? `, on ${ticket}` : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={() => setOpen(!open)}
      >
        <Icon name="clock" size={14} />
        <span className="tracker-label">{label}</span>
        {ticket && !compact && <span className="tracker-ticket">{ticket}</span>}
      </button>
      {open && (
        <div className="tracker-pop pop" role="dialog" aria-label="Time tracker" onPointerDown={(e) => e.stopPropagation()}>
          <p className="tracker-line">
            {paused ? `Paused ${until ? `until ${until}` : "until you resume"}. Nothing is recorded.` : "KAgent records which application and window you work in, on this machine only."}
          </p>
          {ticket && <p className="tracker-line">Current ticket <strong>{ticket}</strong></p>}
          <div className="tracker-actions">
            {paused ? (
              <button className="primary" onClick={act(resumeTracker)}>
                Resume
              </button>
            ) : (
              <>
                {[15, 30, 60].map((m) => (
                  <button key={m} onClick={act(() => pauseTracker(m))}>
                    Pause {m} min
                  </button>
                ))}
                <button onClick={act(() => pauseTracker())}>Pause until resumed</button>
              </>
            )}
            <button
              onClick={act(async () => {
                try {
                  const r = await forgetMinutes(15);
                  notify(`Forgot the last 15 minutes (${r.deleted} deleted, ${r.cut} cut).`, "info");
                } catch (e) {
                  notify(`Forget failed: ${e instanceof Error ? e.message : String(e)}`);
                }
                void refreshTracker();
              })}
            >
              Forget the last 15 minutes
            </button>
            <button
              className="link"
              onClick={() => {
                setOpen(false);
                showView("settings");
                setSection("time-tracker");
              }}
            >
              Time tracker settings
            </button>
          </div>
        </div>
      )}
    </span>
  );
}
