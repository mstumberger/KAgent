// The usage tree as a treemap in plain SVG: rectangles by size, coloured by the top-level folder; a click on a folder zooms in.
import { useMemo } from "react";
import { human } from "../health/api";
import type { Node } from "./api";
import { hue, squarify } from "./layout";

const W = 800;
const H = 440;

export default function Treemap({ node, top, onZoom, onPick, picked }: { node: Node; top: string | null; onZoom: (n: Node) => void; onPick: (n: Node) => void; picked: string }) {
  const placed = useMemo(() => squarify(node.children.map((c) => ({ item: c, value: c.bytes })), { x: 0, y: 0, w: W, h: H }), [node]);
  if (placed.length === 0) return <div className="hint dk-empty">Nothing in this folder takes space.</div>;
  return (
    <svg className="dk-map" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Disk usage of ${node.name}`}>
      {placed.map((p) => {
        const c = p.item;
        const topName = top ?? c.name;
        const label = p.w > 70 && p.h > 34;
        return (
          <g
            key={c.path + c.name}
            className={`dk-rect${c.dir && c.children.length > 0 ? " dk-zoom" : ""}${picked === c.path ? " dk-picked" : ""}`}
            data-path={c.path}
            role="button"
            tabIndex={0}
            onClick={() => (c.dir && c.children.length > 0 ? onZoom(c) : onPick(c))}
            onKeyDown={(e) => {
              if (e.key === "Enter") (c.dir && c.children.length > 0 ? onZoom : onPick)(c);
            }}
          >
            <title>{`${c.path} - ${human(c.bytes)}`}</title>
            <rect x={p.x + 1} y={p.y + 1} width={Math.max(0, p.w - 2)} height={Math.max(0, p.h - 2)} style={{ fill: `hsl(${hue(topName)} 45% var(--dk-l))` }} />
            {label && (
              <text x={p.x + 8} y={p.y + 20} className="dk-label">
                {c.name.length > Math.floor(p.w / 8) ? c.name.slice(0, Math.max(3, Math.floor(p.w / 8) - 1)) + "..." : c.name}
                <tspan x={p.x + 8} dy="16" className="dk-sub">{human(c.bytes)}</tspan>
              </text>
            )}
          </g>
        );
      })}
    </svg>
  );
}
