// A line of daily closes (markets.md sections 5 and 13): a polyline, nothing more, drawn from what the daemon sent. `marks` are indexes of points
// to tick (the days a rule fired in a backtest); `wide` draws it larger for the backtest result.
export default function Spark({ values, label, marks = [], wide = false }: { values: number[]; label: string; marks?: number[]; wide?: boolean }) {
  if (values.length < 2) return <span className="mk-spark empty" aria-label={`${label}: no history yet`}>-</span>;
  const w = wide ? 480 : 90;
  const h = wide ? 120 : 24;
  const pad = wide ? 6 : 2;
  const lo = Math.min(...values);
  const hi = Math.max(...values);
  const span = hi - lo || 1;
  const x = (i: number) => (i / (values.length - 1)) * w;
  const y = (v: number) => h - pad - ((v - lo) / span) * (h - 2 * pad);
  const pts = values.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`).join(" ");
  const up = values[values.length - 1] >= values[0];
  const note = marks.length > 0 ? `, ${marks.length} fire point${marks.length === 1 ? "" : "s"} marked` : "";
  return (
    <svg className={`mk-spark ${up ? "up" : "down"}${wide ? " wide" : ""}`} viewBox={`0 0 ${w} ${h}`} width={wide ? "100%" : w} height={h} preserveAspectRatio="none" role="img" aria-label={`${label}: ${values.length} daily closes, ${up ? "higher" : "lower"} than at the start${note}`}>
      <polyline points={pts} fill="none" strokeWidth="1.5" strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
      {marks.map((i) => (
        <line key={i} className="mk-mark" x1={x(i)} x2={x(i)} y1={y(values[i]) - (wide ? 14 : 4)} y2={y(values[i]) + (wide ? 14 : 4)} />
      ))}
    </svg>
  );
}
