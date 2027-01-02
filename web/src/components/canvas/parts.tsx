// The canvas's own node and edge (flow-canvas.md section 3): the shapes, classes and marks of the diagrams of answers
// (diagram.css), drawn by us inside the library's boxes. The constants `nodeTypes` and `edgeTypes` live here, outside components.
import { Fragment, useEffect } from "react";
import { BaseEdge, getSmoothStepPath, Handle, Position, useInternalNode, useUpdateNodeInternals, type EdgeProps, type NodeProps } from "@xyflow/react";
import { LINE } from "../diagram/text";
import { CORNER, LABEL, NODE } from "../diagram/flow/sizes";
import type { EdgeKind, NodeBox, NodeKind, Point } from "../diagram/flow/types";
import type { CanvasEdge, CanvasNode } from "./toCanvas";

const RADIUS: Partial<Record<NodeKind, number>> = { start: CORNER, ok: 7, fail: 7 };

function Shape({ kind, w, h }: { kind: NodeKind; w: number; h: number }) {
  if (kind === "decision") {
    const c = CORNER - 1;
    return <path className="dg-shape" d={`M${c},0 H${w - c} L${w},${c} V${h - c} L${w - c},${h} H${c} L0,${h - c} V${c} Z`} />;
  }
  return <rect className="dg-shape" width={w} height={h} rx={RADIUS[kind] ?? 3} />;
}

/** The mark beside the colour, in the node's padding. */
function Mark({ kind, h }: { kind: NodeKind; h: number }) {
  if (kind === "service") return <path className="dg-node-mark" d={`M5,6 V${h - 6}`} />;
  if (kind === "ok") return <path className="dg-node-mark" d="M4,9 l3,3 l5,-6" />;
  if (kind === "fail") return <path className="dg-node-mark" d="M4,5 l7,7 M11,5 l-7,7" />;
  if (kind === "wait") return <path className="dg-node-mark" d="M5,5 v8 M10,5 v8" />;
  return null;
}

function Words({ box }: { box: NodeBox }) {
  const cx = box.w / 2;
  return (
    <>
      {box.lines.map((t, j) => <text key={j} className="dg-node-name" x={cx} y={NODE.padY + 11 + j * LINE} textAnchor="middle">{t}</text>)}
      {box.subLines.map((t, j) => <text key={`s${j}`} className="dg-dim" x={cx} y={NODE.padY + 11 + (box.lines.length + j) * LINE} textAnchor="middle">{t}</text>)}
    </>
  );
}

function FlowNodeBox({ id, data, selected, isConnectable }: NodeProps<CanvasNode>) {
  const { box, kind, tone, error, ports } = data;
  // The library measures the ends once; when the outcomes change they are measured again.
  const measure = useUpdateNodeInternals();
  const ends = JSON.stringify(ports ?? null);
  useEffect(() => {
    measure(id);
  }, [id, ends, measure]);
  return (
    <>
      <Handle type="target" position={Position.Top} isConnectable={isConnectable} />
      <svg className="dg-svg dg-flow fl-node" width={box.w} height={box.h} viewBox={`0 0 ${box.w} ${box.h}`} aria-hidden="true">
        <g className={`dg-node dg-n-${kind}${tone ? ` dg-t-${tone}` : ""}`} data-chosen={selected || undefined}>
          <Shape kind={kind} w={box.w} h={box.h} />
          {kind === "store" ? <path className="dg-node-line" d={`M0,4 H${box.w}`} /> : null}
          <Mark kind={kind} h={box.h} />
          <Words box={box} />
        </g>
      </svg>
      {ports ? (
        ports.map((port, i) => {
          const left = `${((i + 1) * 100) / (ports.length + 1)}%`;
          return (
            <Fragment key={port}>
              <Handle type="source" id={port} position={Position.Bottom} isConnectable={isConnectable} style={{ left }} title={port} aria-label={`Wire from ${port}`} />
              {isConnectable && ports.length > 1 && <span className="fl-port" data-port={port} style={{ left, maxWidth: Math.max(40, box.w / ports.length) }}>{port}</span>}
            </Fragment>
          );
        })
      ) : (
        <Handle type="source" position={Position.Bottom} isConnectable={isConnectable} />
      )}
      {error ? <div className="fl-nodeerr">{error}</div> : null}
    </>
  );
}

const EDGE_CLASS: Record<EdgeKind, string> = { normal: "dg-call", async: "dg-async", back: "dg-back", fail: "dg-fail" };

/** The head at the end of a line with right angles, pointing the way the line arrives. */
function head(points: Point[]): string {
  const tip = points[points.length - 1];
  const from = points[points.length - 2];
  const dx = Math.sign(tip.x - from.x);
  const dy = Math.sign(tip.y - from.y);
  const at = (back: number, side: number) => `${tip.x - dx * back - dy * side},${tip.y - dy * back + dx * side}`;
  return `M${at(8, 4.5)} L${at(0, 0)} L${at(8, -4.5)} Z`;
}

function FlowEdgeLine({ id, source, target, sourceX, sourceY, targetX, targetY, data }: EdgeProps<CanvasEdge>) {
  const a = useInternalNode(source)?.internals.positionAbsolute;
  const b = useInternalNode(target)?.internals.positionAbsolute;
  if (!data) return null;
  const still = !!a && !!b && a.x === data.from.x && a.y === data.from.y && b.x === data.to.x && b.y === data.to.y;
  const path = still
    ? `M${data.points.map((p) => `${p.x},${p.y}`).join(" L")}`
    : getSmoothStepPath({ sourceX, sourceY, targetX, targetY })[0];
  const tip = still ? head(data.points) : head([{ x: targetX, y: targetY - 8 }, { x: targetX, y: targetY }]);
  const l = still ? data.label : undefined;
  return (
    <g className={`dg-flow fl-edge ${EDGE_CLASS[data.kind]}`} data-kind={data.kind}>
      <BaseEdge id={id} path={path} className="dg-line" interactionWidth={16} />
      <path className="dg-head-full" d={tip} />
      {l ? (
        <g className="dg-edge-label">
          <rect className="dg-back-fill" x={l.x} y={l.y} width={l.w} height={l.h} rx={3} />
          {l.lines.map((t, j) => <text key={j} x={l.x + l.w / 2} y={l.y + LABEL.padY + 11 + j * LINE} textAnchor="middle">{t}</text>)}
        </g>
      ) : null}
    </g>
  );
}

export const nodeTypes = { flow: FlowNodeBox };
export const edgeTypes = { flow: FlowEdgeLine };
