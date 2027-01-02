// The tab of one workflow (flow-canvas.md section 11). A shipped one is read-only: its boxes move, nothing else. An own one is edited
// as a draft: nothing is live until Save, which sends what the form in Settings sends.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import FlowCanvas, { type CanvasMode, type Editing } from "../../components/canvas/FlowCanvas";
import { canRedo, canUndo, push, redo, undo, type History } from "../../components/canvas/history";
import { place, tidied, type Places } from "../../components/canvas/positions";
import { toCanvas } from "../../components/canvas/toCanvas";
import type { Flow } from "../../components/diagram/flow/types";
import { stepOfError, workflowsApi, type Definition, type Row, type Workers } from "../../settings/workflows/api";
import { api } from "../../api";
import { definitionToFlow, type Picture } from "./definitionToFlow";
import { add, addable, remove, wire, wireRule } from "./draft";
import DraftPanel, { type Chosen } from "./DraftPanel";
import { adopt, isDirty, setDraft, useDraft, type Snapshot } from "./drafts";
import { keep, layoutApi } from "./layoutApi";
import { Undrawn } from "./Picture";
import SidePanel from "./SidePanel";
import { useModels } from "./useModels";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Props {
  row: Row;
  workers: Workers;
  /** The list is read again: after a Save or a copy. */
  onChanged: () => void;
  /** Open the tab of another workflow. */
  onShow: (name: string) => void;
  onEdit: () => void;
}

interface Loaded {
  places: Places;
  /** Why the kept places could not be read: then nothing is changed or written. */
  layoutError: string;
}

/** What was read for this tab: its definition as a draft, and the places. */
function useLoaded(row: Row) {
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const [error, setError] = useState("");
  const drawn = JSON.stringify([row.description, row.steps]);
  useEffect(() => {
    let open = true;
    const layout = layoutApi.get(row.name).then(
      (l) => ({ places: l.nodes, layoutError: "" }),
      (e: unknown) => ({ places: {}, layoutError: why(e) }),
    );
    const def: Promise<Definition> = row.shipped
      ? Promise.resolve({ name: row.name, description: row.description, steps: row.steps })
      : api.get<{ definition: Definition }>(`/api/workflows/${encodeURIComponent(row.name)}`).then((r) => r.definition);
    Promise.all([layout, def]).then(
      ([l, d]) => {
        if (!open) return;
        adopt(row.name, d, l.places);
        setLoaded(l);
        setError("");
      },
      (e: unknown) => {
        if (open) setError(why(e));
      },
    );
    return () => {
      open = false;
    };
    // The row is read through `drawn`: the same definition is not read again.
  }, [row.name, row.shipped, drawn]);
  return { loaded, error };
}

export default function WorkflowTab({ row, workers, onChanged, onShow, onEdit }: Props) {
  const { loaded, error } = useLoaded(row);
  const draft = useDraft(row.name);
  const models = useModels();
  const [chosen, setChosen] = useState<Chosen>(null);
  const [note, setNote] = useState("");
  const [serverError, setServerError] = useState("");
  const [busy, setBusy] = useState(false);
  const good = useRef<Exclude<Picture, { error: string }> | null>(null);

  const def = draft?.history.present.def;
  const places = draft?.history.present.places;
  const picture = useMemo(() => (def ? definitionToFlow(def) : null), [def]);
  // While an id is typed the draft may not be drawable for a moment: the last picture stays.
  if (picture && !("error" in picture)) good.current = picture;
  const drawn = picture && !("error" in picture) ? picture : good.current;
  const made = useMemo(() => (drawn ? toCanvas(drawn.flow) : null), [drawn]);
  const marked = serverError && def ? def.steps[stepOfError(serverError)]?.id : undefined;
  const nodes = useMemo(
    () => (made ? place(made.nodes, places ?? {}).map((n) => (marked && n.id === `step:${marked}` ? { ...n, className: "fl-bad", data: { ...n.data, error: serverError }, ariaLabel: `${n.ariaLabel}. ${serverError}` } : n)) : []),
    [made, places, marked, serverError],
  );

  const change = useCallback(
    (next: (h: History<Snapshot>) => History<Snapshot>) => {
      if (!draft) return;
      const history = next(draft.history);
      if (history === draft.history) return;
      setDraft(row.name, { ...draft, history });
      setServerError("");
      if (JSON.stringify(history.present.places) !== JSON.stringify(draft.history.present.places)) keep(row.name, history.present.places, setNote);
    },
    [draft, row.name],
  );

  const onChosen = useCallback(
    (node: string | null, edge: string | null) => {
      if (!drawn) return;
      const ref = node ? drawn.refs[node] : undefined;
      if (ref) return setChosen(ref);
      const e = edge ? (drawn.flow.edges[Number(edge.slice(1))] as Flow["edges"][number] | undefined) : undefined;
      const from = e?.kind === "back" ? drawn.refs[e.from] : undefined;
      setChosen(from && "step" in from ? { wire: from.step } : null);
    },
    [drawn],
  );

  if (error) return <Undrawn reason={error} />;
  if (!draft || !def || !places || !loaded || !made) {
    if (picture && "error" in picture) return <Undrawn reason={picture.error} />;
    return <div className="fl-state" role="status">Loading the workflow.</div>;
  }
  if (picture && "error" in picture && !good.current) return <Undrawn reason={picture.error} />;

  const edit = (nextDef: Definition, nextPlaces: Places = places) => change((h) => push(h, { def: nextDef, places: nextPlaces }));
  const dirty = isDirty(draft);
  const mode: CanvasMode = loaded.layoutError ? "view" : "edit";
  const history = { undo: () => change(undo), redo: () => change(redo), canUndo: canUndo(draft.history), canRedo: canRedo(draft.history) };
  const moving: Editing = { onMove: (moved) => edit(def, { ...places, ...moved }), onTidy: () => edit(def, tidied(made.nodes)), history };
  const actions: Editing = row.shipped
    ? moving
    : {
        ...moving,
        rule: (source, target) => wireRule(def, source, target),
        onWire: (source, target) => {
          setNote("");
          edit(wire(def, source, target));
        },
        onRemove: (gone, wires) => {
          const r = remove(def, gone, wires);
          setNote(r.refused);
          setChosen(null);
          edit(r.def);
        },
        palette: addable(def),
        onAdd: (item, at) => {
          setNote("");
          const next = add(def, item);
          const added = next === def ? undefined : definitionToFlow(next);
          const id = added && !("error" in added) ? added.flow.nodes.find((n) => !made.nodes.some((m) => m.id === n.id))?.id : undefined;
          edit(next, at && id ? { ...places, [id]: { x: Math.round(at.x), y: Math.round(at.y) } } : places);
        },
      };

  const save = async () => {
    setBusy(true);
    setServerError("");
    const body = { ...def, description: def.description.trim() };
    try {
      await workflowsApi.replace(row.name, body);
      // Saved: the draft has no changes now, and its history goes on.
      setDraft(row.name, { saved: body, history: push(draft.history, { def: body, places }) });
      onChanged();
    } catch (e) {
      setServerError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const duplicate = async () => {
    setBusy(true);
    try {
      const copy = await workflowsApi.duplicate(row.name);
      onChanged();
      onShow(copy.name);
    } catch (e) {
      setNote(why(e));
    } finally {
      setBusy(false);
    }
  };
  const shippedRef = chosen && !("wire" in chosen) ? chosen : undefined;
  const problem = picture && "error" in picture ? picture.error : "";

  return (
    <div className="fl-page">
      {loaded.layoutError && <div className="fl-line" role="alert">The places of the boxes could not be read, so nothing is moved: {loaded.layoutError}</div>}
      <div className="fl-split">
        <FlowCanvas canvasMode={mode} label={row.name} nodes={nodes} edges={made.edges} edit={actions} note={problem || note} onChosen={onChosen} />
        {row.shipped ? (
          <SidePanel row={row} chosen={shippedRef} onEdit={onEdit} onDuplicate={busy ? undefined : () => void duplicate()} />
        ) : (
          <DraftPanel def={def} chosen={chosen} dirty={dirty} busy={busy} serverError={serverError} workers={workers} models={models} onChange={(d) => edit(d)} onSave={() => void save()}
            onDiscard={() => change((h) => push(h, { def: draft.saved, places }))} onEdit={onEdit} />
        )}
      </div>
    </div>
  );
}

