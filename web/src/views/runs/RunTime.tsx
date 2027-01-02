// A run's time as a waterfall (docs/specs/diagrams.md section 10.2). "Now" is taken again when the run is read and, while a span is
// open and the window is visible, every 30 s.
import { useEffect, useMemo, useState } from "react";
import DiagramFigure from "../../components/diagram/DiagramFigure";
import type { Waterfall } from "../../components/diagram/data";
import { runOver, runTime } from "./timeData";
import type { Run } from "./apiTypesRun";

const EVERY = 30_000;

export default function RunTime({ run }: { run: Run }) {
  const [at, setAt] = useState(() => ({ run, now: Date.now() }));
  if (at.run !== run) setAt({ run, now: Date.now() });
  const time = runTime(run, at.now);
  const open = !!time?.open;
  useEffect(() => {
    if (!open) return;
    let timer: ReturnType<typeof setInterval> | undefined;
    const tick = () => setAt((a) => ({ ...a, now: Date.now() }));
    const watch = () => {
      clearInterval(timer);
      timer = undefined;
      if (document.visibilityState !== "visible") return;
      timer = setInterval(tick, EVERY);
    };
    const shown = () => {
      if (document.visibilityState === "visible") tick();
      watch();
    };
    watch();
    document.addEventListener("visibilitychange", shown);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", shown);
    };
  }, [open]);
  const drawn = JSON.stringify(time?.d ?? null);
  const d = useMemo(() => JSON.parse(drawn) as Waterfall | null, [drawn]);
  if (!time || !d) return null;
  return (
    <section className="rn-time" aria-label="Time">
      <h3>Time</h3>
      {time.note && <p className="rn-none rn-time-note">{time.note}</p>}
      <DiagramFigure d={d} badge={runOver(run.state) ? "measured" : "live"} />
    </section>
  );
}
