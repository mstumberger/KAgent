// A sequence drawn: the actors stay at the top while the messages scroll (two drawings in one scroll box). All text is set as
// text; `kind` chooses from a fixed table.
import type { MessageKind, Sequence } from "./data";
import { describeSequence, layoutSequence, type MessageRow } from "./sequence";
import { LINE } from "./text";

const KIND_CLASS: Record<MessageKind, string> = { call: "dg-call", return: "dg-return", async: "dg-async", fail: "dg-fail" };

const MARK_CLASS = { note: "dg-mk-note", open: "dg-mk-open", part: "dg-mk-part", close: "dg-mk-close" };

function Arrow({ r, loopW, loopH }: { r: MessageRow; loopW: number; loopH: number }) {
  // The head points the way the line arrives.
  const tip = r.self ? { x: r.x1, y: r.y + loopH, dir: -1 } : { x: r.x2, y: r.y, dir: r.x2 > r.x1 ? 1 : -1 };
  const back = tip.x - tip.dir * 8;
  const line = r.self ? `M${r.x1},${r.y} h${loopW} v${loopH} h${-loopW}` : `M${r.x1},${r.y} L${r.x2},${r.y}`;
  const head = `M${back},${tip.y - 4.5} L${tip.x},${tip.y} L${back},${tip.y + 4.5}`;
  const filled = r.kind === "call" || r.kind === "fail";
  const mark = r.self ? { x: r.x1 + loopW, y: r.y + loopH / 2 } : { x: tip.x - tip.dir * 17, y: r.y };
  return (
    <g className={KIND_CLASS[r.kind]}>
      <path className="dg-line" d={line} />
      <path className={filled ? "dg-head-full" : "dg-head-open"} d={filled ? `${head} Z` : head} />
      {r.kind === "fail" ? <path className="dg-mark" d={`M${mark.x - 4},${mark.y - 4} l8,8 M${mark.x + 4},${mark.y - 4} l-8,8`} /> : null}
    </g>
  );
}

export default function SequenceView({ d, width }: { d: Sequence; width: number }) {
  const l = layoutSequence(d, width);
  return (
    <>
      <svg className="dg-svg dg-sticky" width={l.width} height={l.headHeight} aria-hidden="true">
        {l.actors.map((a, i) => (
          <g key={i}>
            <rect className="dg-actor" x={a.x} y={4} width={a.w} height={l.headHeight - 8} rx={8} />
            {a.label.map((line, j) => <text key={j} className="dg-actor-name" x={a.cx} y={21 + j * LINE} textAnchor="middle">{line}</text>)}
            {a.sub.map((line, j) => <text key={j} className="dg-dim" x={a.cx} y={21 + (a.label.length + j) * LINE} textAnchor="middle">{line}</text>)}
          </g>
        ))}
      </svg>
      <svg className="dg-svg" width={l.width} height={l.height} role="img" aria-label={d.title}>
        <desc>{describeSequence(d)}</desc>
        {l.actors.map((a, i) => <line key={i} className="dg-life" x1={a.cx} y1={0} x2={a.cx} y2={l.height} />)}
        {l.marks.map((m, i) => (
          <g key={i} className={MARK_CLASS[m.kind]} data-mark={m.kind}>
            <rect x={m.x} y={m.y} width={m.w} height={m.h} rx={m.kind === "note" ? 6 : 0} />
            {m.kind === "note" ? null : <path d={`M${m.x},${m.kind === "close" ? m.y + m.h : m.y} h${m.w}`} />}
            {m.lines.map((line, j) => <text key={j} x={m.x + 7} y={m.y + 14 + j * LINE}>{line}</text>)}
          </g>
        ))}
        {l.rows.map((r, i) => (
          <g key={i} data-kind={r.kind}>
            <Arrow r={r} loopW={l.loopW} loopH={l.loopH} />
            {r.lines.map((line, j) => (
              <text key={j} className="dg-label" x={r.labelX} y={r.labelY + j * LINE} textAnchor={r.self ? "start" : "middle"}>{line}</text>
            ))}
          </g>
        ))}
      </svg>
    </>
  );
}
