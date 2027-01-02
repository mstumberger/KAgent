// A flow of an answer on the editing canvas (diagrams.md section 13.3), over the page. Its own chunk, with the canvas. Nothing is sent
// until "Done" and the confirmation; only the edited diagram goes, the daemon writes the message.
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { api } from "../../../api";
import { useOverlay } from "../../../router/overlays";
import FlowCanvas, { type Editing } from "../../canvas/FlowCanvas";
import { begin, canRedo, canUndo, push, redo, undo, type History } from "../../canvas/history";
import { place, tidied, type Places } from "../../canvas/positions";
import { toCanvas, type CanvasEdge } from "../../canvas/toCanvas";
import type { Flow } from "../data";
import { useChoice } from "../../useChoice";
import Changes from "./Changes";
import { diagramDiff, type Change, type Drawn } from "./diff";
import { addNode, addWire, remove, TOO_MANY_NODES, MAX_NODES, wireRefusal } from "./model";
import Panel, { type Chosen } from "./Panel";
import "./edit.css";

interface Snapshot extends Drawn { places: Places }

/** Edits of a view that was closed by Escape or Back, until the page is loaded again. */
const kept = new Map<string, History<Snapshot>>();

const drawn = (d: Flow, s: Drawn): Flow => ({ ...d, nodes: s.nodes, edges: s.edges });
const start = (d: Flow): History<Snapshot> => begin({ nodes: d.nodes, edges: d.edges, places: tidied(toCanvas(d).nodes) });
const typing = (el: EventTarget) => el instanceof HTMLElement && !!el.closest("input, textarea, select");

interface Props {
  d: Flow;
  /** `<session>/<n>` of the diagram. */
  id: string;
  /** The conversation the edit is sent to. */
  session: string;
  onClose: () => void;
}

export default function EditDiagram({ d, id, session, onClose }: Props) {
  const key = `${session} ${id}`;
  const [history, setHistory] = useState(() => kept.get(key) ?? start(d));
  const [chosen, setChosen] = useState<Chosen>(null);
  const [note, setNote] = useState("");
  /** The list to confirm. */
  const [asking, setAsking] = useState<Change[] | null>(null);
  const [failed, setFailed] = useState("");
  const [busy, setBusy] = useState(false);
  // Two clicks before the buttons are disabled still send once.
  const sending = useRef(false);
  // The daemon refuses the edit without a model: said before the owner starts.
  const { none: noModel } = useChoice(session);
  const root = useRef<HTMLDivElement>(null);
  const [before] = useState(() => document.activeElement as HTMLElement | null);
  const now = history.present;

  useOverlay(true, onClose);
  useEffect(() => {
    root.current?.focus();
    return () => {
      before?.focus?.();
    };
  }, [before]);
  useEffect(() => {
    if (history.past.length || history.future.length) kept.set(key, history);
  }, [key, history]);

  const made = useMemo(() => toCanvas(drawn(d, now)), [d, now]);
  const nodes = useMemo(() => place(made.nodes, now.places), [made, now.places]);

  const edit = (next: Drawn, places: Places = now.places) => {
    setNote("");
    setHistory((h) => push(h, { nodes: next.nodes, edges: next.edges, places }));
  };
  const onChosen = useCallback((node: string | null, edge: string | null) => {
    setChosen(node ? { node } : edge ? { wire: Number(edge.slice(1)) } : null);
  }, []);

  const actions: Editing = {
    rule: (source, target) => wireRefusal(now, source, target),
    onWire: (source, target) => edit(addWire(now, source, target)),
    onRemove: (gone, wires: CanvasEdge[]) => {
      const r = remove(now, gone, wires.map((w) => Number(w.id.slice(1))));
      edit(r.d);
      setNote(r.refused);
      setChosen(null);
    },
    onMove: (moved) => edit(now, { ...now.places, ...moved }),
    onTidy: () => edit(now, tidied(made.nodes)),
    history: { undo: () => setHistory(undo), redo: () => setHistory(redo), canUndo: canUndo(history), canRedo: canRedo(history) },
    palette: [{ id: "node", label: "Box", why: now.nodes.length >= MAX_NODES ? TOO_MANY_NODES : undefined }],
    onAdd: (_, at) => {
      const next = addNode(d, now);
      if (!next) return setNote(TOO_MANY_NODES);
      // A box added by a click stands to the right of the others, level with the highest.
      const right = Math.max(...nodes.map((n) => n.position.x + (n.width ?? 0)));
      const top = Math.min(...nodes.map((n) => n.position.y));
      edit(next.d, { ...now.places, [next.id]: at ? { x: Math.round(at.x), y: Math.round(at.y) } : { x: Math.round(right) + 40, y: Math.round(top) } });
      setNote("A box was added: select it to name it.");
    },
  };

  const done = () => {
    setFailed("");
    const changes = diagramDiff(d, now);
    if (changes.length === 0) return setNote("Nothing changed.");
    setNote("");
    setAsking(changes);
  };
  const cancel = () => {
    kept.delete(key);
    onClose();
  };
  const send = async () => {
    if (sending.current) return;
    sending.current = true;
    setBusy(true);
    setFailed("");
    const diagram = { title: d.title, type: "flow", evidence: d.evidence, source: d.source, nodes: now.nodes, edges: now.edges };
    try {
      await api.post(`/api/sessions/${session}/diagrams/${id.replace("/", ".")}/edit`, { diagram });
      kept.delete(key);
      onClose();
    } catch (e) {
      // The editor stays with the edit; the reason stands next to "Done".
      setAsking(null);
      setFailed(e instanceof Error ? e.message : String(e));
      setBusy(false);
      sending.current = false;
    }
  };
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    // The view is a portal: its keys are its own, not those of the figure under it in React's tree.
    e.stopPropagation();
    if (e.key !== "Escape" || typing(e.target)) return;
    if (sending.current) return;
    if (asking) setAsking(null);
    // With a selection the canvas takes this Escape.
    else if (!chosen) onClose();
  };

  return createPortal(
    <div className="dg-edit" role="dialog" aria-modal="true" aria-label={`Edit ${d.title}`} ref={root} tabIndex={-1} onKeyDown={keys}>
      <div className="dg-head">
        <span className="dg-title">Edit: {d.title}</span>
        {failed ? (
          <span className="dg-head-note dg-refused" role="alert">
            {failed}
          </span>
        ) : (
          noModel && <span className="dg-head-note">No chat model is selected: pick one before "Done" can send (Settings, Models).</span>
        )}
        <span className="dg-actions">
          <button type="button" className="dg-button primary" data-edit="done" disabled={busy} onClick={done}>
            Done
          </button>
          <button type="button" className="dg-button" data-edit="cancel" disabled={busy} onClick={cancel}>
            Cancel
          </button>
        </span>
      </div>
      <div className="dg-edit-body">
        <FlowCanvas canvasMode="edit" label={d.title} nodes={nodes} edges={made.edges} edit={actions} note={note} onChosen={onChosen} />
        <Panel d={now} chosen={chosen} onChange={edit} />
      </div>
      {asking && <Changes changes={asking} busy={busy} onSend={() => void send()} onKeep={() => setAsking(null)} onCancel={cancel} />}
    </div>,
    document.body,
  );
}
