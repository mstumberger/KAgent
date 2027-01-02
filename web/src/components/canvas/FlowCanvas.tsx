// The canvas (flow-canvas.md section 3), on @xyflow/react. This file is the ONE place that says what may be changed: `canvasMode`.
// Positions are our layout's; the caller gives the component a new `key` when the picture changes.
import { useCallback, type KeyboardEvent, type MouseEvent } from "react";
import { Controls, MiniMap, ReactFlow, useEdgesState, useNodesState, type OnSelectionChangeFunc } from "@xyflow/react";
import "@xyflow/react/base.css";
import "../diagram/diagram.css";
import "./canvas.css";
import { edgeTypes, nodeTypes } from "./parts";
import type { CanvasEdge, CanvasNode } from "./toCanvas";

export type CanvasMode = "view" | "edit";

interface Props {
  canvasMode: CanvasMode;
  nodes: CanvasNode[];
  edges: CanvasEdge[];
  label: string;
  /** A double click on a node, or Enter on it. */
  onOpen?: (id: string) => void;
  onChosen?: (id: string | null) => void;
}

const FIT = { padding: 0.12, maxZoom: 1 };

export default function FlowCanvas({ canvasMode, nodes, edges, label, onOpen, onChosen }: Props) {
  const edit = canvasMode === "edit";
  const [shown, , onNodesChange] = useNodesState<CanvasNode>(nodes);
  const [lines, , onEdgesChange] = useEdgesState<CanvasEdge>(edges);
  const onSelectionChange = useCallback<OnSelectionChangeFunc<CanvasNode, CanvasEdge>>((s) => onChosen?.(s.nodes[0]?.id ?? null), [onChosen]);
  const onDouble = useCallback((_: MouseEvent, n: CanvasNode) => onOpen?.(n.id), [onOpen]);
  const onKeys = (e: KeyboardEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.key === "Enter" && el.classList.contains("react-flow__node") && el.dataset.id) onOpen?.(el.dataset.id);
  };
  return (
    <div className="fl-canvas" data-mode={canvasMode} onKeyDown={onKeys}>
      <ReactFlow
        aria-label={label}
        nodes={shown}
        edges={lines}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        onNodesChange={onNodesChange}
        onEdgesChange={onEdgesChange}
        onSelectionChange={onSelectionChange}
        onNodeDoubleClick={onDouble}
        nodesDraggable={edit}
        nodesConnectable={edit}
        edgesReconnectable={edit}
        edgesFocusable={edit}
        deleteKeyCode={edit ? "Delete" : null}
        elementsSelectable
        nodesFocusable
        zoomOnDoubleClick={false}
        fitView
        fitViewOptions={FIT}
        minZoom={0.2}
        maxZoom={2}
      >
        <Controls showInteractive={false} fitViewOptions={FIT} />
        <MiniMap pannable zoomable ariaLabel="Overview of the canvas" />
      </ReactFlow>
    </div>
  );
}
