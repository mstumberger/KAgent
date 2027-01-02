// The frame round a diagram (docs/specs/diagrams.md section 5): title, badge, Full size and Save, then the drawing. It takes the
// checked data, so a diagram of an answer, a run and a Mermaid fence all look and work the same.
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { createPortal } from "react-dom";
import Icon from "../Icon";
import { useOverlay } from "../../router/overlays";
import { EVIDENCE, type DiagramData, type Source } from "./data";
import { useEditable } from "./editing";
import FlowView, { type Clearable } from "./FlowView";
import SaveButtons from "./SaveButtons";
import SequenceView from "./SequenceView";
import WaterfallView from "./WaterfallView";
import "./diagram.css";

// The editor brings the canvas: loaded at the first "Edit" (section 13.3).
const EditDiagram = lazy(() => import("./edit/EditDiagram"));

/** What the diagram was drawn from (section 13.1), as one line of text. */
const fromLine = (source: Source[]) => source.map((s) => (s.workflow !== undefined ? `workflow ${s.workflow}` : `${s.file}${s.symbol !== undefined ? ` (${s.symbol})` : ""}`)).join(", ");

/** The width laid out for before the box is measured. */
const FIRST_WIDTH = 680;

/** The drawing in a box that scrolls on its own, laid out for the box's width. */
function Scrolled({ d, className }: { d: Exclude<DiagramData, { type: "flow" }>; className: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(FIRST_WIDTH);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      if (el.clientWidth > 0) setWidth(el.clientWidth);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, []);
  return (
    <div className={`dg-scroll ${className}`} ref={box} tabIndex={0} role="group" aria-label={`${d.title}, drawing`}>
      {d.type === "sequence" ? <SequenceView d={d} width={width} /> : <WaterfallView d={d} width={width} />}
    </div>
  );
}

/** The drawing of any type. A flow has its own box, with zoom. */
function Drawing({ d, full, handle, onChosen, least }: { d: DiagramData; full: boolean; handle?: Ref<Clearable>; onChosen?: (id: string | null) => void; least?: number }) {
  return d.type === "flow" ? <FlowView d={d} full={full} handle={handle} onChosen={onChosen} least={least} /> : <Scrolled d={d} className={full ? "dg-scroll-full" : "dg-scroll-inline"} />;
}

/** The drawing over the page: Escape and Back close it, and the focus goes back where it was. In a flow the first Escape clears
 *  what is chosen. */
function FullSize({ d, badge, onClose }: { d: DiagramData; badge: string; onClose: () => void }) {
  useOverlay(true, onClose);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  const button = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const drawing = useRef<Clearable>(null);
  const [before] = useState(() => document.activeElement as HTMLElement | null);
  useEffect(() => {
    button.current?.focus();
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (!drawing.current?.clear()) close.current();
    };
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("keydown", key, true);
      before?.focus?.();
    };
  }, [before]);
  return createPortal(
    <div className="dg-full" role="dialog" aria-modal="true" aria-label={d.title} ref={root}>
      <div className="dg-head">
        <span className="dg-title">{d.title}</span>
        <span className="dg-badge">{badge}</span>
        <span className="dg-actions">
          <SaveButtons root={root} title={d.title} />
          <button type="button" ref={button} className="dg-button" aria-label="Close" onClick={onClose}>
            <Icon name="close" size={14} />
          </button>
        </span>
      </div>
      <Drawing d={d} full handle={drawing} />
    </div>,
    document.body,
  );
}

/** `badge` replaces the evidence for a drawing no model vouches for; `actions` stand before the frame's own buttons. Keep `d` the
 *  same object while its content is the same: the layout is made again for a new one. `body` stands in place of the drawing
 *  (the source of a Mermaid diagram): then there is nothing to enlarge or save.
 *  `onChosen`: the node chosen in a flow; `least`: the smallest size a flow opens at in the page. */
export default function DiagramFigure({ d, id, badge, actions, body, onChosen, least }: { d: DiagramData; id?: string; badge?: string; actions?: ReactNode; body?: ReactNode; onChosen?: (id: string | null) => void; least?: number }) {
  const [full, setFull] = useState(false);
  const figure = useRef<HTMLElement>(null);
  const said = badge ?? EVIDENCE[d.evidence];
  const session = useEditable(id, d.type);
  const [editing, setEditing] = useState(false);
  return (
    <figure className="dg" data-diagram={id} data-type={d.type} ref={figure}>
      <figcaption className="dg-head">
        <span className="dg-title">{d.title}</span>
        <span className="dg-badge">{said}</span>
        <span className="dg-actions">
          {actions}
          {body ? null : (
            <>
              {session && (
                <button type="button" className="dg-button" data-edit="open" onClick={() => setEditing(true)}>
                  Edit
                </button>
              )}
              <button type="button" className="dg-button" onClick={() => setFull(true)}>
                Full size
              </button>
              <SaveButtons root={figure} title={d.title} />
            </>
          )}
        </span>
      </figcaption>
      {body ?? <Drawing d={d} full={false} onChosen={onChosen} least={least} />}
      {d.source?.length ? <div className="dg-from">from: {fromLine(d.source)}</div> : null}
      {editing && session && d.type === "flow" && id !== undefined ? (
        <Suspense fallback={null}>
          <EditDiagram d={d} id={id} session={session} onClose={() => setEditing(false)} />
        </Suspense>
      ) : null}
      {full ? <FullSize d={d} badge={said} onClose={() => setFull(false)} /> : null}
    </figure>
  );
}
