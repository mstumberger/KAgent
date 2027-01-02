// The tab of one graph flow (flow-canvas.md section 13): its definition on the canvas, where its boxes move.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import FlowCanvas, { type Editing } from "../../components/canvas/FlowCanvas";
import { canRedo, canUndo, push, redo, undo, type History } from "../../components/canvas/history";
import { place, tidied, type Places } from "../../components/canvas/positions";
import { toCanvas } from "../../components/canvas/toCanvas";
import { adopt, setDraft, useDraft, type Snapshot } from "./drafts";
import { flowsApi, type FlowDefinition, type NodeKinds } from "./flowApi";
import { flowPicture, type FlowPicture } from "./flowGraph";
import { keep, layoutApi } from "./layoutApi";
import Undrawn from "./Undrawn";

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

export default function FlowTab({ name, listed }: Props) {
  const { loaded, error } = useLoaded(name, listed);
  const draft = useDraft<FlowDefinition>(name);
  const [note, setNote] = useState("");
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

  if (error) return <Undrawn reason={error} what="flow" />;
  if (!draft || !def || !places || !loaded || !made || !drawn) {
    if (picture && "error" in picture) return <Undrawn reason={picture.error} what="flow" />;
    return <div className="fl-state" role="status">Loading the flow.</div>;
  }

  const move = (next: Places) => change((h) => push(h, { def, places: next }));
  const moving: Editing = {
    history: { undo: () => change(undo), redo: () => change(redo), canUndo: canUndo(draft.history), canRedo: canRedo(draft.history) },
    onMove: (moved) => move({ ...places, ...moved }),
    onTidy: () => move(tidied(made.nodes)),
  };

  return (
    <div className="fl-page">
      {loaded.layoutError && <div className="fl-line" role="alert">The places of the boxes could not be read, so nothing is moved: {loaded.layoutError}</div>}
      <div className="fl-split">
        <FlowCanvas canvasMode={loaded.layoutError ? "view" : "edit"} label={name} nodes={nodes} edges={made.edges} edit={moving} note={(picture && "error" in picture ? picture.error : "") || note} />
      </div>
    </div>
  );
}
