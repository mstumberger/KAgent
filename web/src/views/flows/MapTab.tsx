// The Map (flow-canvas.md sections 5 and 12): the workflows and what starts them, drawn and edited. Every change is applied when it
// is made, by the daemon's own route, and has an undo that calls the opposite one.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import FlowCanvas, { type Editing } from "../../components/canvas/FlowCanvas";
import { place, tidied, type At, type Places } from "../../components/canvas/positions";
import { toCanvas, type CanvasEdge, type CanvasNode } from "../../components/canvas/toCanvas";
import { Confirm } from "../../settings/ui";
import { workflowsApi, type Listed } from "../../settings/workflows/api";
import { triggersApi, type Trigger, type TriggerBody, type TriggerList } from "../../settings/workflows/triggersApi";
import { keep, layoutApi } from "./layoutApi";
import { describe, mapRule, NEW_GITHUB, NEW_SCHEDULE, removals, triggerName, type Removal } from "./mapEdit";
import { createdCommand, deleteTrigger, editedCommand, scheduleBody, scheduleCommand, setSchedule, updateCommand } from "./mapOps";
import MapPanel, { type Panel } from "./MapPanel";
import { mapState, record, setMapState, step, useMapState } from "./mapStore";
import { mapToFlow, schedulesOf } from "./mapToFlow";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));
const PENDING = { [NEW_SCHEDULE]: "Schedule", [NEW_GITHUB]: "GitHub pull request" } as const;
type Pending = keyof typeof PENDING;

/** The box of a thing that is not saved yet. */
function pendingNode(id: Pending, at: At): CanvasNode {
  const [made] = toCanvas({ title: "", evidence: "from_source", type: "flow", nodes: [{ id, label: PENDING[id], sub: "not saved: wire it to a workflow", kind: "external" }], edges: [] }).nodes;
  return { ...made, position: at, className: "fl-new" };
}

interface Props {
  list: Listed;
  triggers: Trigger[];
  hashes: TriggerList["workflows"];
  mode: string;
  onChanged: () => void;
  onOpen: (workflow: string) => void;
}

export default function MapTab({ list, triggers, hashes, mode, onChanged, onOpen }: Props) {
  const rows = list.workflows;
  const { places, done, undone } = useMapState();
  const [layoutError, setLayoutError] = useState("");
  const [note, setNote] = useState("");
  const [pending, setPending] = useState<Partial<Record<Pending, At>>>({});
  const [panel, setPanel] = useState<Panel | null>(null);
  const [asking, setAsking] = useState<Removal[] | null>(null);
  const busy = useRef(false);

  useEffect(() => {
    let open = true;
    layoutApi.get(null).then(
      (l) => {
        if (open) setMapState({ places: l.nodes });
      },
      (e: unknown) => {
        if (!open) return;
        setLayoutError(why(e));
        setMapState({ places: {} });
      },
    );
    return () => {
      open = false;
    };
  }, []);

  const drawn = JSON.stringify(mapToFlow(rows, schedulesOf(rows), triggers));
  const picture = useMemo(() => JSON.parse(drawn) as ReturnType<typeof mapToFlow>, [drawn]);
  const made = useMemo(() => toCanvas(picture.flow), [picture]);
  const nodes = useMemo(() => {
    const left = Math.min(0, ...made.nodes.map((n) => n.position.x)) - 220;
    const extra = (Object.keys(pending) as Pending[]).map((id, i) => pendingNode(id, pending[id] ?? { x: left, y: i * 90 }));
    return [...place(made.nodes, places ?? {}), ...extra];
  }, [made, places, pending]);
  const data = { rows, triggers };

  /** One change at a time: its result is said, and the lists are read again. */
  const apply = async (what: () => Promise<void>) => {
    if (busy.current) return;
    busy.current = true;
    setNote("");
    try {
      await what();
    } catch (e) {
      setNote(why(e));
    } finally {
      busy.current = false;
      onChanged();
    }
  };
  const drop = (id: Pending) =>
    setPending((p) => {
      const next = { ...p };
      delete next[id];
      return next;
    });

  const moveTo = (next: Places) => {
    setMapState({ places: next });
    keep(null, next, setNote);
  };
  const move = (next: Places) => {
    const before = mapState().places ?? {};
    record({ label: "move", undo: async () => moveTo(before), redo: async () => moveTo(next) });
    moveTo(next);
  };

  const wire = (source: string, target: string) => {
    const to = target.slice(2);
    if (source === NEW_SCHEDULE) return setPanel({ new: "schedule", workflow: to });
    const from = source === NEW_GITHUB ? null : source.slice(2);
    const body: Partial<TriggerBody> = {
      name: triggerName(triggers, from ?? "github", to),
      workflow: to,
      source: from === null ? { type: "github", repositories: [], events: ["pr_updated"], labels: [], branches: [], ignoreBots: true, ignoreDrafts: true, pollMinutes: 10 } : { type: "run", workflows: [from], outcomes: ["done"], project: null },
    };
    setPanel({ new: "trigger", body });
  };

  const remove = async (items: Removal[]) => {
    for (const r of items) {
      if (r.kind === "schedule") {
        const schedule = rows.find((w) => w.name === r.workflow)?.schedule;
        if (!schedule) continue;
        await setSchedule(r.workflow, null);
        record(scheduleCommand(r.workflow, scheduleBody(schedule), null));
        continue;
      }
      const t = triggers.find((x) => x.id === r.id);
      if (!t) continue;
      if (r.kind === "trigger") record(await deleteTrigger(t, hashes.find((h) => h.name === t.workflow)?.hash ?? "", mode));
      else if (t.source.type === "run") {
        const source = { ...t.source, workflows: t.source.workflows.filter((w) => w !== r.from) };
        await triggersApi.update(t.id, { source });
        record(updateCommand(`change ${t.name}`, t.id, { source: t.source }, { source }));
      }
    }
    setPanel(null);
  };

  const onRemove = (gone: string[], wires: CanvasEdge[]) => {
    for (const id of gone) if (id === NEW_SCHEDULE || id === NEW_GITHUB) drop(id);
    const r = removals(data, gone, wires.map((w) => picture.wires[Number(w.id.slice(1))]).filter(Boolean));
    setNote(r.refused);
    if (r.list.length > 0) setAsking(r.list);
  };

  const onChosen = useCallback(
    (node: string | null, edge: string | null) => {
      const ref = edge ? picture.wires[Number(edge.slice(1))] : undefined;
      if (node?.startsWith("sch:")) setPanel({ schedule: node.slice(4) });
      else if (node?.startsWith("trg:")) setPanel({ triggers: [node.slice(4)] });
      else if (ref?.type === "schedule") setPanel({ schedule: ref.workflow });
      else if (ref?.type === "trigger") setPanel({ triggers: ref.ids });
      else if (node) setPanel(null);
    },
    [picture],
  );
  const openNode = useCallback(
    (node: string) => {
      const name = picture.workflows[node];
      if (name) onOpen(name);
    },
    [picture, onOpen],
  );

  if (places === null) return <div className="fl-state" role="status">Loading the Map.</div>;

  const edit: Editing = {
    rule: (source, target) => mapRule(data, source, target),
    onWire: wire,
    onRemove,
    onMove: (moved) => {
      const kept: Places = {};
      for (const [id, at] of Object.entries(moved)) {
        if (id === NEW_SCHEDULE || id === NEW_GITHUB) setPending((p) => ({ ...p, [id]: at }));
        else kept[id] = at;
      }
      if (Object.keys(kept).length > 0) move({ ...places, ...kept });
    },
    onTidy: () => move(tidied(made.nodes)),
    history: { undo: () => void apply(() => step(true)), redo: () => void apply(() => step(false)), canUndo: done.length > 0, canRedo: undone.length > 0 },
    palette: [
      { id: NEW_SCHEDULE, label: PENDING[NEW_SCHEDULE], why: NEW_SCHEDULE in pending ? "One is already on the canvas." : undefined },
      { id: NEW_GITHUB, label: PENDING[NEW_GITHUB], why: NEW_GITHUB in pending ? "One is already on the canvas." : undefined },
    ],
    onAdd: (id, at) => setPending((p) => (id in p ? p : { ...p, [id]: at })),
  };

  return (
    <>
      {layoutError && <div className="fl-line" role="alert">The places of the boxes could not be read, so nothing is moved: {layoutError}</div>}
      <div className="fl-split">
        <FlowCanvas canvasMode={layoutError ? "view" : "edit"} label={picture.flow.title} nodes={nodes} edges={made.edges} edit={edit} note={note} onOpen={openNode} onChosen={onChosen} />
        {panel && (
          <MapPanel panel={panel} rows={rows} triggers={triggers} hashes={hashes} mode={mode} onClose={() => setPanel(null)}
            onCreated={async (body) => {
              const t = await triggersApi.create(body);
              record(createdCommand(t.id, body));
              if (body.source.type === "github") drop(NEW_GITHUB);
              setPanel({ triggers: [t.id] });
              setNote("The trigger is made. It is off: switch it on when you want it.");
              onChanged();
            }}
            onSaved={async (before, body) => {
              record(await editedCommand(before, await triggersApi.update(before.id, body)));
              onChanged();
            }}
            onSwitch={async (t, on) => {
              await triggersApi.update(t.id, { enabled: on });
              record(updateCommand(`switch ${t.name}`, t.id, { enabled: !on }, { enabled: on }));
              onChanged();
            }}
            onSchedule={(workflow) =>
              void apply(async () => {
                const before = rows.find((w) => w.name === workflow)?.schedule;
                const after = (await workflowsApi.list()).workflows.find((w) => w.name === workflow)?.schedule;
                record(scheduleCommand(workflow, before ? scheduleBody(before) : null, after ? scheduleBody(after) : null));
                drop(NEW_SCHEDULE);
                setPanel(after ? { schedule: workflow } : null);
              })
            }
          />
        )}
      </div>
      {asking && (
        <Confirm title="Delete from the Map?" body={describe(data, asking)} confirmLabel="Delete" danger onCancel={() => setAsking(null)}
          onConfirm={() => {
            const items = asking;
            setAsking(null);
            void apply(() => remove(items));
          }} />
      )}
    </>
  );
}
