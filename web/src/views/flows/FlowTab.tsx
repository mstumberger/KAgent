// The tab of one graph flow (flow-canvas.md section 13): its definition as a draft on the canvas.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import FlowCanvas, { type CanvasMode, type Editing } from "../../components/canvas/FlowCanvas";
import { canRedo, canUndo, push, redo, undo, type History } from "../../components/canvas/history";
import { place, tidied, type Places } from "../../components/canvas/positions";
import { toCanvas, type CanvasEdge } from "../../components/canvas/toCanvas";
import type { Workers } from "../../settings/workflows/api";
import { adopt, isDirty, setDraft, useDraft, type Snapshot } from "./drafts";
import { flowsApi, type FlowDefinition, type NodeKinds } from "./flowApi";
import { addable, addNode, removeFlow, renameNode, setField, wire, wireRule } from "./flowEdit";
import { flowPicture, type FlowPicture } from "./flowGraph";
import FlowPanel from "./FlowPanel";
import { keep, layoutApi } from "./layoutApi";
import Undrawn from "./Undrawn";
import { useFlowChoices } from "./useFlowChoices";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Loaded {
  kinds: NodeKinds;
  places: Places;
  layoutError: string;
}

interface Props {
  name: string;
  /** What the list says of the flow: when it changes, the definition is read again. */
  listed: string;
  workflows: string[];
  workers: Workers;
}

function useLoaded(name: string, listed: string) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    let open = true;
    const layout = layoutApi.get({ flow: name }).then(
      (l) => ({ places: l.nodes, layoutError: "" }),
      (e: unknown) => ({ places: {}, layoutError: why(e) }),
    );
    Promise.all([layout, flowsApi.get(name), flowsApi.kinds()]).then(
      ([l, d, kinds]) => {
        if (!open) return;
        adopt<FlowDefinition>(name, d.definition, l.places);
        setLoaded({ ...l, kinds });
        setError("");
      },
      (e: unknown) => {
        if (open) setError(why(e));
      },
    );
    return () => {
      open = false;
    };
  }, [name, listed]);
  return { loaded, error };
}

export default function FlowTab({ name, listed, workflows, workers }: Props) {
  const { loaded, error } = useLoaded(name, listed);
  const draft = useDraft<FlowDefinition>(name);
  const choices = useFlowChoices();
  const [chosen, setChosen] = useState<{ node: string } | { edge: number } | null>(null);
  const [note, setNote] = useState("");
  /** Texts of JSON fields as typed, by `node field`: one that is no object is not in the draft, and Save is off. */
  const [raw, setRaw] = useState<Record<string, string>>({});
  const good = useRef<FlowPicture | null>(null);

  const def = draft?.history.present.def;
  const places = draft?.history.present.places;
  const kinds = loaded?.kinds;
  const picture = useMemo(() => (def && kinds ? flowPicture(def, kinds.kinds) : null), [def, kinds]);
  if (picture && !("error" in picture)) good.current = picture;
  const drawn = picture && !("error" in picture) ? picture : good.current;
  const made = useMemo(() => (drawn ? toCanvas(drawn.flow, { nodes: drawn.ports, edges: drawn.from }) : null), [drawn]);
  const nodes = useMemo(() => (made ? place(made.nodes, places ?? {}) : []), [made, places]);

  const change = useCallback(
    (next: (h: History<Snapshot<FlowDefinition>>) => History<Snapshot<FlowDefinition>>) => {
      if (!draft) return;
      const history = next(draft.history);
      if (history === draft.history) return;
      setDraft(name, { ...draft, history });
      if (JSON.stringify(history.present.places) !== JSON.stringify(draft.history.present.places)) keep({ flow: name }, history.present.places, setNote);
    },
    [draft, name],
  );

  const onChosen = useCallback(
    (node: string | null, edge: string | null) => {
      if (node) return setChosen({ node });
      const ref = edge ? drawn?.refs[Number(edge.slice(1))] : undefined;
      setChosen(ref && "edges" in ref ? { edge: ref.edges[0] } : null);
    },
    [drawn],
  );

  if (error) return <Undrawn reason={error} what="flow" />;
  if (!draft || !def || !places || !loaded || !made || !drawn) {
    if (picture && "error" in picture) return <Undrawn reason={picture.error} what="flow" />;
    return <div className="fl-state" role="status">Loading the flow.</div>;
  }

  const edit = (next: FlowDefinition, nextPlaces: Places = places) => change((h) => push(h, { def: next, places: nextPlaces }));
  const mode: CanvasMode = loaded.layoutError ? "view" : "edit";
  const actions: Editing = {
    history: { undo: () => change(undo), redo: () => change(redo), canUndo: canUndo(draft.history), canRedo: canRedo(draft.history) },
    onMove: (moved) => edit(def, { ...places, ...moved }),
    onTidy: () => edit(def, tidied(made.nodes)),
    rule: (source, target, port) => wireRule(def, source, target, port),
    onWire: (source, target, port) => {
      setNote("");
      edit(wire(def, source, target, port));
    },
    onRemove: (gone, wires: CanvasEdge[]) => {
      const refs = wires.map((w) => drawn.refs[Number(w.id.slice(1))]).filter(Boolean);
      const r = removeFlow(def, gone, refs.flatMap((x) => ("edges" in x ? x.edges : [])));
      setNote(refs.some((x) => "each" in x) ? "This line is the node field of a for each: change it in its form." : r.refused);
      setChosen(null);
      edit(r.def);
    },
    palette: addable(def, loaded.kinds.kinds, loaded.kinds.limits.nodes ?? 40),
    onAdd: (kind, at) => {
      const info = loaded.kinds.kinds.find((k) => k.kind === kind);
      if (!info) return;
      setNote("");
      const added = addNode(def, info);
      edit(added.def, at ? { ...places, [added.id]: { x: Math.round(at.x), y: Math.round(at.y) } } : places);
    },
  };

  return (
    <div className="fl-page">
      {loaded.layoutError && <div className="fl-line" role="alert">The places of the boxes could not be read, so nothing is moved: {loaded.layoutError}</div>}
      <div className="fl-split">
        <FlowCanvas canvasMode={mode} label={name} nodes={nodes} edges={made.edges} edit={actions} note={(picture && "error" in picture ? picture.error : "") || note} onChosen={onChosen} />
        <FlowPanel def={def} chosen={chosen} kinds={loaded.kinds} choices={{ ...choices, workflows, workers }} dirty={isDirty(draft)} raw={raw}
          onRaw={(key, text) => setRaw((r) => {
            const next = { ...r };
            if (text === null) delete next[key];
            else next[key] = text;
            return next;
          })}
          onChange={(d) => edit(d)}
          onField={(id, field, value) => edit(setField(def, id, field, value, loaded.kinds.kinds))}
          onRename={(old, id) => {
            const at = places[old];
            const next: Places = { ...places };
            if (at) {
              delete next[old];
              next[id] = at;
            }
            edit(renameNode(def, old, id, loaded.kinds.kinds), next);
            setChosen({ node: id });
          }}
          onDiscard={() => {
            setRaw({});
            change((h) => push(h, { def: draft.saved, places }));
          }} />
      </div>
    </div>
  );
}
