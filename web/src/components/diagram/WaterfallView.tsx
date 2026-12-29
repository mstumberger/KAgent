// A waterfall drawn: the axis stays at the top while the rows scroll. All text is set as text; `status` chooses from a fixed table.
import type { SpanStatus, Waterfall } from "./data";
import { LINE } from "./text";
import { describeWaterfall, layoutWaterfall, type SpanRow } from "./waterfall";

const STATUS_CLASS: Record<SpanStatus, string> = { ok: "dg-ok", error: "dg-error", cancelled: "dg-cancelled", running: "dg-running" };
const BAR = 12;

function Bar({ r }: { r: SpanRow }) {
  const y = r.top + 3;
  const cls = `${STATUS_CLASS[r.status]} ${r.parent ? "dg-bar-outline" : "dg-bar"}`;
  // A running span has no right edge.
  if (r.open) {
    return (
      <g className={cls}>
        <rect className="dg-open-fill" x={r.barX} y={y} width={r.barW} height={BAR} />
        <path className="dg-open-edge" d={`M${r.barX + r.barW},${y} H${r.barX} V${y + BAR} H${r.barX + r.barW}`} />
      </g>
    );
  }
  return <rect className={cls} x={r.barX} y={y} width={r.barW} height={BAR} rx={Math.min(2, r.barW / 2)} />;
}

export default function WaterfallView({ d, width }: { d: Waterfall; width: number }) {
  const l = layoutWaterfall(d, width);
  return (
    <>
      <svg className="dg-svg dg-sticky" width={l.width} height={l.headHeight} aria-hidden="true">
        <text className="dg-total" x={8} y={16}>{l.total}</text>
        {l.ticks.map((t, i) => (
          <g key={i}>
            <text className="dg-dim dg-tick-label" x={t.x} y={l.headHeight - 8} textAnchor="middle">{t.label}</text>
            <line className="dg-grid" x1={t.x} y1={l.headHeight - 4} x2={t.x} y2={l.headHeight} />
          </g>
        ))}
      </svg>
      <svg className="dg-svg" width={l.width} height={l.height} role="img" aria-label={d.title}>
        <desc>{describeWaterfall(l)}</desc>
        {l.ticks.map((t, i) => <line key={i} className="dg-grid" x1={t.x} y1={0} x2={t.x} y2={l.height} />)}
        {l.rows.map((r, i) => (
          <g key={i} data-status={r.status}>
            {/* The row's name for a screen reader and on hover: the status in words, not only as a colour. */}
            <title>{r.words}</title>
            {r.name.map((line, j) => <text key={j} className="dg-label dg-span-name" x={r.nameX} y={r.top + 13 + j * LINE}>{line}</text>)}
            <Bar r={r} />
            <text className={`dg-duration ${STATUS_CLASS[r.status]}`} x={r.durationX} y={r.top + 13}>{r.duration}</text>
          </g>
        ))}
      </svg>
    </>
  );
}
