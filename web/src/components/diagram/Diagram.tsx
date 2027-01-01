// A diagram in an answer (docs/specs/diagrams.md section 5): the marker's data is fetched once, checked again and drawn as SVG in
// the page. It is its own chunk, loaded at the first diagram. All text is set as text, so no frame is needed.
import { useEffect, useLayoutEffect, useRef, useState, type Ref } from "react";
import { createPortal } from "react-dom";
import Icon from "../Icon";
import { useOverlay } from "../../router/overlays";
import { EVIDENCE, parseDiagram, type DiagramData } from "./data";
import FlowView, { type Clearable } from "./FlowView";
import SaveButtons from "./SaveButtons";
import SequenceView from "./SequenceView";
import WaterfallView from "./WaterfallView";
import "./diagram.css";

const TOKEN_KEY = "kagent.token";
/** The width laid out for before the box is measured. */
const FIRST_WIDTH = 680;

/** What was fetched: a diagram, `"missing"` (404), `"broken"` (not a diagram). A failed ask is not kept. */
type Got = DiagramData | "missing" | "broken";
const fetched = new Map<string, Promise<Got>>();

function diagramOf(id: string): Promise<Got> {
  const known = fetched.get(id);
  if (known) return known;
  const pending = fetch(`/api/diagrams/${id}`, { headers: { Authorization: `Bearer ${localStorage.getItem(TOKEN_KEY) ?? ""}` }, cache: "no-store" })
    .then(async (res): Promise<Got> => {
      if (res.status === 404) return "missing";
      if (!res.ok) throw new Error(`diagram ${id}: HTTP ${res.status}`);
      const raw: unknown = await res.json().catch(() => null);
      return parseDiagram(raw) ?? "broken";
    })
    .catch((error: unknown) => {
      fetched.delete(id);
      throw error;
    });
  fetched.set(id, pending);
  return pending;
}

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
function Drawing({ d, full, handle }: { d: DiagramData; full: boolean; handle?: Ref<Clearable> }) {
  return d.type === "flow" ? <FlowView d={d} full={full} handle={handle} /> : <Scrolled d={d} className={full ? "dg-scroll-full" : "dg-scroll-inline"} />;
}

/** The drawing over the page: Escape and Back close it, and the focus goes back where it was. In a flow the first Escape clears
 *  what is chosen. */
function FullSize({ d, onClose }: { d: DiagramData; onClose: () => void }) {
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
        <span className="dg-badge">{EVIDENCE[d.evidence]}</span>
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

export default function Diagram({ id }: { id: string }) {
  const [got, setGot] = useState<{ id: string; value: Got | "failed" } | null>(null);
  const [full, setFull] = useState(false);
  const figure = useRef<HTMLElement>(null);
  useEffect(() => {
    let alive = true;
    diagramOf(id).then(
      (value) => {
        if (alive) setGot({ id, value });
      },
      () => {
        if (alive) setGot({ id, value: "failed" });
      },
    );
    return () => {
      alive = false;
    };
  }, [id]);

  if (got?.id !== id) return <div className="dg-note" role="status" aria-label="diagram is loading" />;
  const d = got.value;
  if (typeof d === "string") {
    const said = d === "missing" ? "diagram no longer available" : d === "broken" ? "diagram could not be drawn" : "diagram could not be loaded";
    return <div className="dg-note" role="note">{said}</div>;
  }
  return (
    <figure className="dg" data-diagram={id} data-type={d.type} ref={figure}>
      <figcaption className="dg-head">
        <span className="dg-title">{d.title}</span>
        <span className="dg-badge">{EVIDENCE[d.evidence]}</span>
        <span className="dg-actions">
          <button type="button" className="dg-button" onClick={() => setFull(true)}>
            Full size
          </button>
          <SaveButtons root={figure} title={d.title} />
        </span>
      </figcaption>
      <Drawing d={d} full={false} />
      {full ? <FullSize d={d} onClose={() => setFull(false)} /> : null}
    </figure>
  );
}
