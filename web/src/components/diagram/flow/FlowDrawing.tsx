// The layout of a flow drawn (diagrams.md section 9.3). All text is set as text. A kind chooses a shape and a mark from fixed
// tables; nothing of the data reaches a class name, a style, an id or an address. Lines first, then the labels' backgrounds, so a
// line runs behind its own label.
import { memo, type KeyboardEvent, type MouseEvent } from "react";
import { LINE } from "../text";
import { describeFlow } from "./describe";
import type { Lit } from "./paths";
import { CORNER, LABEL, NODE, TITLE } from "./sizes";
import type { EdgeKind, EdgeLine, Flow, FlowLayout, NodeBox, NodeKind, NodeTone, Point } from "./types";

const KIND_CLASS: Record<NodeKind, string> = {
  start: "dg-n-start", step: "dg-n-step", decision: "dg-n-decision", service: "dg-n-service", store: "dg-n-store",
  external: "dg-n-external", wait: "dg-n-wait", ok: "dg-n-ok", fail: "dg-n-fail",
};
const TONE_CLASS: Record<NodeTone, string> = { active: " dg-t-active", attention: " dg-t-attention", off: " dg-t-off" };
const KIND_WORD: Record<NodeKind, string> = {
  start: "start", step: "step", decision: "decision", service: "service", store: "store", external: "external", wait: "wait", ok: "success", fail: "failure",
};
const EDGE_CLASS: Record<EdgeKind, string> = { normal: "dg-call", async: "dg-async", back: "dg-back", fail: "dg-fail" };
const RADIUS: Partial<Record<NodeKind, number>> = { start: CORNER, ok: 7, fail: 7 };

function shape(kind: NodeKind, { x, y, w, h }: NodeBox) {
  if (kind === "decision") {
    const c = CORNER - 1;
    return <path className="dg-shape" d={`M${x + c},${y} H${x + w - c} L${x + w},${y + c} V${y + h - c} L${x + w - c},${y + h} H${x + c} L${x},${y + h - c} V${y + c} Z`} />;
  }
  return <rect className="dg-shape" x={x} y={y} width={w} height={h} rx={RADIUS[kind] ?? 3} />;
}

/** The mark beside the colour, in the node's padding. */
function mark(kind: NodeKind, { x, y, h }: NodeBox) {
  if (kind === "store") return null;
  if (kind === "service") return <path className="dg-node-mark" d={`M${x + 5},${y + 6} V${y + h - 6}`} />;
  if (kind === "ok") return <path className="dg-node-mark" d={`M${x + 4},${y + 9} l3,3 l5,-6`} />;
  if (kind === "fail") return <path className="dg-node-mark" d={`M${x + 4},${y + 5} l7,7 M${x + 11},${y + 5} l-7,7`} />;
  if (kind === "wait") return <path className="dg-node-mark" d={`M${x + 5},${y + 5} v8 M${x + 10},${y + 5} v8`} />;
  return null;
}

/** The head at the end of the line, pointing the way the line arrives; a failing line has a cross before it. */
function Head({ kind, points }: { kind: EdgeKind; points: Point[] }) {
  const tip = points[points.length - 1];
  const from = points[points.length - 2];
  const dx = Math.sign(tip.x - from.x);
  const dy = Math.sign(tip.y - from.y);
  const at = (back: number, side: number) => `${tip.x - dx * back - dy * side},${tip.y - dy * back + dx * side}`;
  const open = kind === "async";
  const head = `M${at(8, 4.5)} L${at(0, 0)} L${at(8, -4.5)}`;
  const cross = { x: tip.x - dx * 14, y: tip.y - dy * 14 };
  return (
    <>
      <path className={open ? "dg-head-open" : "dg-head-full"} d={open ? head : `${head} Z`} />
      {kind === "fail" ? <path className="dg-mark" d={`M${cross.x - 4},${cross.y - 4} l8,8 M${cross.x + 4},${cross.y - 4} l-8,8`} /> : null}
    </>
  );
}

const line = (e: EdgeLine) => `M${e.points.map((p) => `${p.x},${p.y}`).join(" L")}`;

export interface NodeHandlers {
  /** The node that holds the drawing's one Tab stop. */
  stop: string;
  onChoose: (id: string, e: MouseEvent) => void;
  onKey: (id: string, e: KeyboardEvent) => void;
}

interface Props extends NodeHandlers { flow: Flow; layout: FlowLayout; scale: number; lit: Lit | null; chosen: string[] }

function FlowDrawing({ flow, layout, scale, lit, chosen, stop, onChoose, onKey }: Props) {
  const dim = (on: boolean) => (lit && !on ? true : undefined);
  return (
    <svg className="dg-svg dg-flow" width={layout.width * scale} height={layout.height * scale} viewBox={`0 0 ${layout.width} ${layout.height}`} role="group" aria-label={flow.title}>
      <desc>{describeFlow(flow)}</desc>
      {layout.groups.map((g, i) => <rect key={i} className="dg-group" x={g.x} y={g.y} width={g.w} height={g.h} rx={8} />)}
      {layout.edges.map((e) => {
        const kind = flow.edges[e.index].kind;
        return (
          <g key={e.index} className={EDGE_CLASS[kind]} data-edge={e.index} data-dim={dim(!!lit?.edges.has(e.index))}>
            <path className="dg-line" d={line(e)} />
            <Head kind={kind} points={e.points} />
          </g>
        );
      })}
      {layout.edges.map(({ index, label }) =>
        label ? (
          <g key={index} className="dg-edge-label" data-dim={dim(!!lit?.edges.has(index))}>
            <rect className="dg-back-fill" x={label.x} y={label.y} width={label.w} height={label.h} rx={3} />
            {label.lines.map((t, j) => <text key={j} x={label.x + label.w / 2} y={label.y + LABEL.padY + 11 + j * LINE} textAnchor="middle">{t}</text>)}
          </g>
        ) : null,
      )}
      {layout.groups.map(({ title }, i) => (
        <g key={i} className="dg-group-title">
          <rect className="dg-back-fill" x={title.x} y={title.y} width={title.w} height={title.h} rx={3} />
          {title.lines.map((t, j) => <text key={j} className="dg-dim" x={title.x + TITLE.padX} y={title.y + TITLE.padY + 11 + j * LINE}>{t}</text>)}
        </g>
      ))}
      {layout.nodes.map((n, i) => {
        const data = flow.nodes[i];
        const name = [data.label, data.sub, KIND_WORD[data.kind], data.group ? `in ${data.group}` : ""].filter(Boolean).join(", ");
        const cx = n.x + n.w / 2;
        return (
          <g key={i} className={`dg-node ${KIND_CLASS[data.kind]}${data.tone ? TONE_CLASS[data.tone] : ""}`} role="button" aria-label={name} aria-pressed={chosen.includes(n.id)} data-node={n.id}
            data-chosen={chosen.includes(n.id) || undefined} data-dim={dim(!!lit?.nodes.has(n.id))} tabIndex={n.id === stop ? 0 : -1}
            onClick={(e) => onChoose(n.id, e)} onKeyDown={(e) => onKey(n.id, e)}>
            {shape(data.kind, n)}
            {data.kind === "store" ? <path className="dg-node-line" d={`M${n.x},${n.y + 4} H${n.x + n.w}`} /> : null}
            {mark(data.kind, n)}
            {n.lines.map((t, j) => <text key={j} className="dg-node-name" x={cx} y={n.y + NODE.padY + 11 + j * LINE} textAnchor="middle">{t}</text>)}
            {n.subLines.map((t, j) => <text key={`s${j}`} className="dg-dim" x={cx} y={n.y + NODE.padY + 11 + (n.lines.length + j) * LINE} textAnchor="middle">{t}</text>)}
          </g>
        );
      })}
    </svg>
  );
}

export default memo(FlowDrawing);
