// A sparkline of the last daily closes (markets.md section 5): a polyline, nothing more. Drawn from what the daemon sent.
export default function Spark({ values, label }: { values: number[]; label: string }) {
  if (values.length < 2) return <span className="mk-spark empty" aria-label={`${label}: no history yet`}>-</span>;
  const w = 90;
  const h = 24;
  const lo = Math.min(...values);
  const hi = Math.max(...values);
  const span = hi - lo || 1;
  const pts = values.map((v, i) => `${((i / (values.length - 1)) * w).toFixed(1)},${(h - 2 - ((v - lo) / span) * (h - 4)).toFixed(1)}`).join(" ");
  const up = values[values.length - 1] >= values[0];
  return (
    <svg className={`mk-spark ${up ? "up" : "down"}`} viewBox={`0 0 ${w} ${h}`} width={w} height={h} role="img" aria-label={`${label}: ${values.length} daily closes, ${up ? "higher" : "lower"} than at the start`}>
      <polyline points={pts} fill="none" strokeWidth="1.5" strokeLinejoin="round" strokeLinecap="round" />
    </svg>
  );
}
