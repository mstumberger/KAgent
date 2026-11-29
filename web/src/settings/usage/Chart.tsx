// The bars of the Usage page: one bar for each day of the range, stacked by who used it, drawn with plain SVG (no chart library).
// A text alternative says the same in words; each bar has a title with its day and its numbers.
import { count } from "../../usage";
import { SOURCES, SOURCE_LABEL, niceMax, perDay, type Metric, type ReportRow } from "./report";

const W = 640;
const H = 200;
const PAD = { top: 10, right: 8, bottom: 26, left: 40 };

const dayLabel = (iso: string) => new Date(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10))).toLocaleDateString("en-US", { month: "short", day: "numeric" });

export default function Chart({ rows, days, metric }: { rows: ReportRow[]; days: string[]; metric: Metric }) {
  const bars = perDay(rows, days, metric);
  const top = niceMax(Math.max(0, ...bars.map((b) => b.total)));
  const inner = { w: W - PAD.left - PAD.right, h: H - PAD.top - PAD.bottom };
  const step = inner.w / bars.length;
  const bw = Math.max(2, Math.min(40, step * 0.7));
  const y = (v: number) => PAD.top + inner.h - (v / top) * inner.h;
  const every = Math.ceil(bars.length / 8);
  const unit = metric === "requests" ? "requests" : "tokens";
  const busiest = bars.reduce((a, b) => (b.total > a.total ? b : a), bars[0]);
  const summary = `${metric === "requests" ? "Requests" : "Tokens"} per day, ${bars.length} day${bars.length === 1 ? "" : "s"}, ${count(bars.reduce((s, b) => s + b.total, 0))} in all; the busiest day is ${dayLabel(busiest.day)} with ${count(busiest.total)}.`;
  return (
    <div className="up-chart">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={summary} preserveAspectRatio="xMidYMid meet" data-bars={bars.length} data-metric={metric}>
        {[0, 0.5, 1].map((f) => (
          <g key={f}>
            <line className="up-grid" x1={PAD.left} x2={W - PAD.right} y1={y(top * f)} y2={y(top * f)} />
            <text className="up-axis" x={PAD.left - 6} y={y(top * f) + 4} textAnchor="end">
              {count(Math.round(top * f))}
            </text>
          </g>
        ))}
        {bars.map((b, i) => {
          const x = PAD.left + i * step + (step - bw) / 2;
          let acc = 0;
          return (
            <g key={b.day} className="up-bar" data-day={b.day} data-total={b.total}>
              <title>{`${dayLabel(b.day)}: ${count(b.total)} ${unit}`}</title>
              {SOURCES.filter((s) => b.by[s] > 0).map((s) => {
                const from = acc;
                acc += b.by[s];
                return <rect key={s} className={`up-seg s-${s}`} data-source={s} data-value={b.by[s]} x={x} width={bw} y={y(acc)} height={Math.max(0, y(from) - y(acc))} />;
              })}
              {i % every === 0 && (
                <text className="up-axis" x={x + bw / 2} y={H - 8} textAnchor="middle">
                  {dayLabel(b.day)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
      <ul className="up-legend" aria-label="Who used it">
        {SOURCES.map((s) => (
          <li key={s}>
            <span className={`up-swatch s-${s}`} aria-hidden="true" />
            {SOURCE_LABEL[s]}
          </li>
        ))}
      </ul>
    </div>
  );
}
