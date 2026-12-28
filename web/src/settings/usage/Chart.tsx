// The bars of the Usage page: one bar for each day of the range, stacked by who used it, drawn with plain SVG (no chart library).
// A text alternative says the same in words; each bar has a title with its day and its numbers. A cost is drawn in one currency only.
import { count } from "../../usage";
import { SOURCES, SOURCE_LABEL, money, niceMax, perDay, spentOf, type Bar, type Metric, type ReportRow } from "./report";

const W = 640;
const H = 200;
const PAD = { top: 10, right: 8, bottom: 26, left: 40 };

const dayLabel = (iso: string) => new Date(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10))).toLocaleDateString("en-US", { month: "short", day: "numeric" });

const METRICS: { id: Metric; label: string }[] = [
  { id: "requests", label: "Requests" },
  { id: "tokens", label: "Tokens" },
  { id: "cost", label: "Cost" },
];

/** What the chart shows: the switch above it. */
export function MetricSwitch({ metric, onChange }: { metric: Metric; onChange: (m: Metric) => void }) {
  return (
    <div className="up-range" role="group" aria-label="Chart shows">
      {METRICS.map((m) => (
        <button key={m.id} type="button" className={metric === m.id ? "primary" : ""} aria-pressed={metric === m.id} data-metric={m.id} onClick={() => onChange(m.id)}>
          {m.label}
        </button>
      ))}
    </div>
  );
}

/** A day's cost in words: an estimate is marked, and requests of unknown cost are never shown as $0.00. */
function costWords(b: Bar, currency: string): string {
  const unknown = b.unpriced > 0 ? `${b.unpriced} request${b.unpriced === 1 ? "" : "s"} of unknown cost` : "";
  if (b.total === 0 && unknown) return unknown;
  return [`${b.estimated > 0 ? "≈ " : ""}${money(b.total, currency)}`, unknown].filter(Boolean).join(", plus ");
}

export default function Chart({ rows, days, metric }: { rows: ReportRow[]; days: string[]; metric: Metric }) {
  const spent = metric === "cost" ? spentOf(rows.filter((r) => days.includes(r.day))) : [];
  if (metric === "cost" && spent.length > 1) {
    return (
      <p className="hint" data-cost="currencies">
        Costs in more than one currency are not drawn: {spent.map((s) => `${s.estimated ? "≈ " : ""}${money(s.amount, s.currency)}`).join(", ")}.
      </p>
    );
  }
  if (metric === "cost" && spent.length === 0) {
    return (
      <p className="hint" data-cost="none">
        {rows.some((r) => (r.unpriced ?? 0) > 0) ? "No cost is known in this range." : "Nothing was spent in this range."}
      </p>
    );
  }
  const currency = spent[0]?.currency ?? "";
  const bars = perDay(rows, days, metric);
  const top = niceMax(Math.max(0, ...bars.map((b) => b.total)));
  const inner = { w: W - PAD.left - PAD.right, h: H - PAD.top - PAD.bottom };
  const step = inner.w / bars.length;
  const bw = Math.max(2, Math.min(40, step * 0.7));
  const y = (v: number) => PAD.top + inner.h - (v / top) * inner.h;
  const every = Math.ceil(bars.length / 8);
  const value = (b: Bar) => (metric === "cost" ? costWords(b, currency) : `${count(b.total)} ${metric}`);
  // An axis label of a cost keeps the digits a small amount needs.
  const tick = (v: number) => (metric !== "cost" ? count(Math.round(v)) : `${currency === "USD" ? "$" : ""}${Number(v.toPrecision(3))}`);
  const busiest = bars.reduce((a, b) => (b.total > a.total ? b : a), bars[0]);
  const sum = bars.reduce((s, b) => s + b.total, 0);
  const unknown = bars.reduce((s, b) => s + b.unpriced, 0);
  const many = `${bars.length} day${bars.length === 1 ? "" : "s"}`;
  const summary =
    metric === "cost"
      ? `Cost per day, ${many}, ${spent[0].estimated ? "≈ " : ""}${money(sum, currency)} in all; the busiest day is ${dayLabel(busiest.day)} with ${money(busiest.total, currency)}.${unknown > 0 ? ` ${unknown} requests of unknown cost are not in it.` : ""}`
      : `${metric === "requests" ? "Requests" : "Tokens"} per day, ${many}, ${count(sum)} in all; the busiest day is ${dayLabel(busiest.day)} with ${count(busiest.total)}.`;
  return (
    <div className="up-chart">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={summary} preserveAspectRatio="xMidYMid meet" data-bars={bars.length} data-metric={metric}>
        {[0, 0.5, 1].map((f) => (
          <g key={f}>
            <line className="up-grid" x1={PAD.left} x2={W - PAD.right} y1={y(top * f)} y2={y(top * f)} />
            <text className="up-axis" x={PAD.left - 6} y={y(top * f) + 4} textAnchor="end">
              {tick(top * f)}
            </text>
          </g>
        ))}
        {bars.map((b, i) => {
          const x = PAD.left + i * step + (step - bw) / 2;
          let acc = 0;
          return (
            <g key={b.day} className="up-bar" data-day={b.day} data-total={b.total}>
              <title>{`${dayLabel(b.day)}: ${value(b)}`}</title>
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
