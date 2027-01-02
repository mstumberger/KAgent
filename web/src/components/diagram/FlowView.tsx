// A flow in the page (diagrams.md sections 9.3 to 9.5): the zoom buttons, the box that scrolls, the drawing and the line that
// says what is lit. The layout is made once for the data; choosing a node does not make it again.
import { useEffect, useImperativeHandle, useMemo, useState, type KeyboardEvent, type Ref } from "react";
import FlowDrawing from "./flow/FlowDrawing";
import { goTo } from "./flow/keys";
import { layoutFlow } from "./flow/layout";
import { choose, litBy, shortest, type Choice } from "./flow/paths";
import type { Flow } from "./flow/types";
import { useZoom } from "./flow/useZoom";

/** What the view over the page asks before its Escape closes it. */
export interface Clearable {
  /** True when there was something to clear. */
  clear: () => boolean;
}

const HINT = "Choose a node to see what is before and after it.";

/** False when a later version of the flow no longer has what was chosen. */
function stands(d: Flow, choice: Choice): boolean {
  const has = (id: string) => d.nodes.some((n) => n.id === id);
  return "node" in choice ? has(choice.node) : has(choice.from) && has(choice.to) && shortest(d, choice.from, choice.to) !== null;
}

/** `onChosen` hears which one node is chosen: `null` for none or for a path. `least`: the smallest size it opens at. */
export default function FlowView({ d, full, handle, onChosen, least }: { d: Flow; full: boolean; handle?: Ref<Clearable>; onChosen?: (id: string | null) => void; least?: number }) {
  const layout = useMemo(() => {
    performance.mark("dg-flow-layout");
    return layoutFlow(d);
  }, [d]);
  /** The first node of the reading order: the drawing opens there, and it holds the Tab stop until the keys or a click move it. */
  const first = useMemo(() => [...layout.nodes].sort((a, b) => a.y - b.y || a.x - b.x)[0], [layout]);
  const { box, scale, pan, zoomIn, zoomOut, fit } = useZoom(layout, first.x + first.w / 2, full, least);
  const [state, setState] = useState<{ choice: Choice | null; note: string }>({ choice: null, note: "" });
  const choice = state.choice && stands(d, state.choice) ? state.choice : null;
  const note = choice ? state.note : "";
  if (state.choice && !choice) setState({ choice: null, note: "" });
  const one = choice && "node" in choice ? choice.node : null;
  useEffect(() => {
    onChosen?.(one);
  }, [one, onChosen]);
  const lit = useMemo(() => (choice ? litBy(d, choice) : null), [d, choice]);
  const chosen = useMemo(() => (!choice ? [] : "node" in choice ? [choice.node] : [choice.from, choice.to]), [choice]);
  const [stop, setStop] = useState<string | null>(null);

  const pick = (id: string | null) => setState((now) => choose(d, now.choice, id));
  const clear = () => {
    if (!choice) return false;
    setState({ choice: null, note: "" });
    return true;
  };
  useImperativeHandle(handle, () => ({ clear }));

  const find = (id: string) => [...(box.current?.querySelectorAll<SVGGElement>("[data-node]") ?? [])].find((g) => g.dataset.node === id);
  const onKey = (id: string, e: KeyboardEvent) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      e.stopPropagation();
      pick(id);
      return;
    }
    const to = goTo(layout.nodes, id, e.key);
    if (to === null) return;
    e.preventDefault();
    e.stopPropagation();
    setStop(to);
    const next = find(to);
    next?.focus({ preventScroll: true });
    next?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  return (
    <div className={`dg-flow-view${full ? " dg-flow-full" : ""}`}>
      <div className="dg-zoom" role="group" aria-label="Zoom">
        <button type="button" className="dg-button" aria-label="Zoom out" title="Zoom out" onClick={zoomOut}>-</button>
        <span className="dg-scale">{Math.round(scale * 100)}%</span>
        <button type="button" className="dg-button" aria-label="Zoom in" title="Zoom in" onClick={zoomIn}>+</button>
        <button type="button" className="dg-button" onClick={fit}>Fit</button>
      </div>
      <div
        className={`dg-scroll dg-pan ${full ? "dg-scroll-full" : "dg-scroll-inline"}`} ref={box} role="group" aria-label={`${d.title}, drawing`} {...pan}
        onClick={(e) => {
          if (!(e.target as Element).closest("[data-node]")) pick(null);
        }}
        onKeyDown={(e) => {
          // Over the page the view's own listener takes Escape, and asks here first.
          if (e.key !== "Escape" || full || !clear()) return;
          e.preventDefault();
          e.stopPropagation();
        }}
        tabIndex={-1}
      >
        <FlowDrawing
          flow={d} layout={layout} scale={scale} lit={lit} chosen={chosen} stop={stop !== null && d.nodes.some((n) => n.id === stop) ? stop : first.id}
          onChoose={(id, e) => {
            e.stopPropagation();
            setStop(id);
            (e.currentTarget as SVGGElement).focus({ preventScroll: true });
            pick(id);
          }}
          onKey={onKey}
        />
      </div>
      <div className="dg-said" role="status">{lit ? `${note}${lit.words}` : <span className="dg-hint">{HINT}</span>}</div>
    </div>
  );
}
