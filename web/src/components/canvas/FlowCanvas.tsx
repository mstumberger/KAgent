// The canvas (flow-canvas.md sections 3 and 9), on @xyflow/react. This file is the ONE place that says what may be changed:
// `canvasMode`, and in `edit` what the caller can do. It changes nothing itself: a drag, a wire and a deletion are told to the
// caller, which gives back the nodes and edges as they are then.
import { useCallback, useEffect, useRef, useState, type DragEvent, type KeyboardEvent, type MouseEvent } from "react";
import {
  Controls,
  MiniMap,
  ReactFlow,
  type OnConnectEnd,
  type OnEdgesChange,
  type OnNodesChange,
  type OnSelectionChangeFunc,
  type ReactFlowInstance,
} from "@xyflow/react";
import "@xyflow/react/base.css";
import "../diagram/diagram.css";
import "./canvas.css";
import { Palette, PALETTE_TYPE, Toolbar, WirePicker, type PaletteItem } from "./EditTools";
import { commandOf, wireTargets } from "./keys";
import { ARIA } from "./labels";
import { edgeTypes, nodeTypes } from "./parts";
import { movedFrom, type At, type Places } from "./positions";
import type { CanvasEdge, CanvasNode } from "./toCanvas";

export type CanvasMode = "view" | "edit";

/** What the owner may do here; what is not given cannot be done. */
export interface Editing {
  /** Why this wire is refused, or null when it may be drawn. */
  rule?: (source: string, target: string, port?: string) => string | null;
  /** `port`: the outcome the wire leaves on, on a box with several ends. */
  onWire?: (source: string, target: string, port?: string) => void;
  onRemove?: (nodes: string[], edges: CanvasEdge[]) => void;
  onMove?: (moved: Places) => void;
  onTidy?: () => void;
  history?: { undo: () => void; redo: () => void; canUndo: boolean; canRedo: boolean };
  palette?: PaletteItem[];
  onAdd?: (id: string, at?: At) => void;
}

interface Props {
  canvasMode: CanvasMode;
  nodes: CanvasNode[];
  edges: CanvasEdge[];
  label: string;
  edit?: Editing;
  /** What the caller has to say about the last thing done, e.g. why something cannot be deleted. */
  note?: string;
  /** A double click on a node, or Enter on it. */
  onOpen?: (id: string) => void;
  /** What is selected: a node, else a wire; both null when the selection is cleared. */
  onChosen?: (node: string | null, edge: string | null) => void;
}

// The first view and the Fit button (flow-canvas.md section 3). A plain number here is pixels to the library, so the share is a "%".
const FIT = { padding: "5%", maxZoom: 1 } as const;
const MANY = ["Shift", "Meta", "Control"];
const WHY_ENDS = "A wire goes from the lower end of a box to the upper end of another.";

const typing = (el: EventTarget) => el instanceof HTMLElement && !!el.closest("input, textarea, select, [contenteditable=true]");
const nameOf = (n: CanvasNode) => n.ariaLabel?.split(",")[0] ?? n.id;

export default function FlowCanvas({ canvasMode, nodes, edges, label, edit, note, onOpen, onChosen }: Props) {
  const can: Editing = canvasMode === "edit" ? (edit ?? {}) : {};
  const [shown, setShown] = useState(nodes);
  const [lines, setLines] = useState(edges);
  const [picked, setPicked] = useState<{ nodes: string[]; edges: string[] }>({ nodes: [], edges: [] });
  const [refused, setRefused] = useState("");
  const [wiring, setWiring] = useState("");
  /** The outcome chosen from the keyboard, before the target. */
  const [port, setPort] = useState("");
  const flow = useRef<ReactFlowInstance<CanvasNode, CanvasEdge> | null>(null);
  const box = useRef<HTMLDivElement>(null);
  // Tidy makes another picture, so it is fitted again; a frame later, when the new places are in the library.
  const [tidies, setTidies] = useState(0);
  useEffect(() => {
    if (!tidies) return;
    const frame = requestAnimationFrame(() => void flow.current?.fitView(FIT));
    return () => cancelAnimationFrame(frame);
  }, [tidies]);

  // What the caller gives is what is drawn; the selection and the measured sizes stay.
  useEffect(() => {
    setShown((old) => nodes.map((n, i) => {
      // A box whose id changed where it stood (a step renamed while typing) stays selected.
      const renamed = old.length === nodes.length && old[i] && !nodes.some((m) => m.id === old[i].id) ? old[i] : undefined;
      const before = old.find((o) => o.id === n.id) ?? renamed;
      return before ? { ...n, selected: before.selected, measured: before.measured } : n;
    }));
  }, [nodes]);
  useEffect(() => {
    setLines((old) => edges.map((e) => ({ ...e, selected: old.find((o) => o.id === e.id && o.source === e.source && o.target === e.target)?.selected })));
  }, [edges]);

  const moveTo = can.onMove;
  const onNodesChange = useCallback<OnNodesChange<CanvasNode>>(
    (changes) => {
      setShown((now) => changes.applyTo(now));
      // A move that has ended: the drag let go, or an arrow key.
      const ended: Places = {};
      for (const c of changes.getByType("position")) if (!c.dragging && c.position) ended[c.id] = c.position;
      const moved = movedFrom(nodes, ended);
      if (Object.keys(moved).length > 0) moveTo?.(moved);
    },
    [nodes, moveTo],
  );
  const onEdgesChange = useCallback<OnEdgesChange<CanvasEdge>>((changes) => setLines((now) => changes.applyTo(now)), []);
  const onSelectionChange = useCallback<OnSelectionChangeFunc<CanvasNode, CanvasEdge>>(
    (s) => {
      const next = { nodes: s.nodes.map((n) => n.id), edges: s.edges.map((e) => e.id) };
      setPicked((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
    },
    [],
  );
  // The caller hears of a selection only when it is another one, not when the picture is made again.
  const said = useRef("");
  useEffect(() => {
    const node = picked.nodes[0] ?? null;
    const edge = node ? null : (picked.edges[0] ?? null);
    const now = JSON.stringify([node, edge]);
    if (now === said.current) return;
    said.current = now;
    onChosen?.(node, edge);
  }, [picked, onChosen]);

  const wire = (source: string, target: string, from?: string) => {
    const why = can.rule?.(source, target, from) ?? null;
    setRefused(why ?? "");
    if (!why) can.onWire?.(source, target, from);
  };
  const connectEnd: OnConnectEnd = (_, s) => {
    if (s.isValid || !s.fromNode || !s.toNode || s.fromNode.id === s.toNode.id) return;
    const [from, to] = s.fromHandle?.type === "target" ? [s.toNode.id, s.fromNode.id] : [s.fromNode.id, s.toNode.id];
    setRefused(can.rule?.(from, to, (s.fromHandle?.type === "target" ? s.toHandle?.id : s.fromHandle?.id) ?? undefined) ?? WHY_ENDS);
  };
  const remove = () => {
    if (!can.onRemove || picked.nodes.length + picked.edges.length === 0) return;
    setRefused("");
    // A box that is selected takes its wires with it; a selection box also marks them.
    const wires = lines.filter((e) => picked.edges.includes(e.id) && !picked.nodes.includes(e.source) && !picked.nodes.includes(e.target));
    can.onRemove(picked.nodes, wires);
    // What was focused may be gone: the canvas keeps the keys (Ctrl+Z).
    box.current?.focus();
  };
  const tidy = () => {
    can.onTidy?.();
    setTidies((n) => n + 1);
  };
  const startWire = () => {
    if (!can.onWire || picked.nodes.length !== 1) return;
    const ports = shown.find((n) => n.id === picked.nodes[0])?.data.ports;
    if (ports?.length === 0) return setRefused(can.rule?.(picked.nodes[0], "") ?? WHY_ENDS);
    setPort(ports?.length === 1 ? ports[0] : "");
    setWiring(picked.nodes[0]);
  };
  const endWire = () => {
    setWiring("");
    requestAnimationFrame(() => box.current?.querySelector<HTMLElement>(".react-flow__node.selected")?.focus());
  };

  const onKeys = (e: KeyboardEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.key === "Enter" && el.classList.contains("react-flow__node") && el.dataset.id) onOpen?.(el.dataset.id);
    const command = commandOf(e, typing(el));
    if (!command || canvasMode !== "edit") return;
    const run = { undo: can.history?.undo, redo: can.history?.redo, delete: can.onRemove && remove, wire: can.onWire && startWire }[command];
    if (!run) return;
    e.preventDefault();
    run();
  };
  const over = (e: DragEvent) => {
    if (can.onAdd && e.dataTransfer.types.includes(PALETTE_TYPE)) e.preventDefault();
  };
  const drop = (e: DragEvent) => {
    const id = e.dataTransfer.getData(PALETTE_TYPE);
    if (!id || !can.onAdd) return;
    e.preventDefault();
    can.onAdd(id, flow.current?.screenToFlowPosition({ x: e.clientX, y: e.clientY }));
  };
  const onDouble = useCallback((_: MouseEvent, n: CanvasNode) => onOpen?.(n.id), [onOpen]);
  const source = shown.find((n) => n.id === wiring);
  const words = refused || note || "";
  const asked = source?.data.ports && !port ? source.data.ports : undefined;

  return (
    <div className="fl-work" data-mode={canvasMode} onKeyDown={onKeys}>
      {can.palette && <Palette items={can.palette} onAdd={(id) => can.onAdd?.(id)} />}
      <div className="fl-canvas" data-mode={canvasMode} ref={box} tabIndex={-1} onDragOver={over} onDrop={drop}>
        {canvasMode === "edit" && (
          <Toolbar
            {...can.history}
            onTidy={can.onTidy && tidy}
            onWire={can.onWire && startWire}
            onRemove={can.onRemove && remove}
            canWire={picked.nodes.length === 1}
            canRemove={picked.nodes.length + picked.edges.length > 0}
          />
        )}
        <div className="fl-note" role="status">
          {words}
        </div>
        <div className="fl-flow">
          <ReactFlow
            aria-label={label}
            ariaLabelConfig={ARIA}
            nodes={shown}
            edges={lines}
            nodeTypes={nodeTypes}
            edgeTypes={edgeTypes}
            onInit={(i) => (flow.current = i)}
            onNodesChange={onNodesChange}
            onEdgesChange={onEdgesChange}
            onSelectionChange={onSelectionChange}
            onNodeDoubleClick={onDouble}
            onNodeClick={() => setRefused("")}
            isValidConnection={(c) => !can.rule || can.rule(c.source, c.target, c.sourceHandle ?? undefined) === null}
            onConnect={(c) => wire(c.source, c.target, c.sourceHandle ?? undefined)}
            onConnectStart={() => setRefused("")}
            onConnectEnd={connectEnd}
            nodesDraggable={!!can.onMove}
            nodesConnectable={!!can.onWire}
            edgesReconnectable={false}
            edgesFocusable={!!can.onRemove}
            deleteKeyCode={null}
            multiSelectionKeyCode={MANY}
            elementsSelectable
            nodesFocusable
            zoomOnDoubleClick={false}
            fitView
            fitViewOptions={FIT}
            minZoom={0.2}
            maxZoom={2}
          >
            <Controls showInteractive={false} fitViewOptions={FIT} />
            <MiniMap pannable zoomable />
          </ReactFlow>
        </div>
        {source && asked && <WirePicker key="port" from={`${nameOf(source)} on`} targets={asked.map((p) => ({ id: p, name: p }))} onPick={setPort} onClose={endWire} />}
        {source && !asked && (
          <WirePicker
            key="target"
            from={port ? `${nameOf(source)} (${port})` : nameOf(source)}
            targets={wireTargets(shown, source.id, can.rule && ((a, b) => can.rule!(a, b, port || undefined))).map((n) => ({ id: n.id, name: nameOf(n) }))}
            onPick={(to) => {
              endWire();
              wire(source.id, to, port || undefined);
            }}
            onClose={endWire}
          />
        )}
      </div>
    </div>
  );
}
