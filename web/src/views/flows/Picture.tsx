// A drawn flow on the canvas, or the reason it cannot be drawn (flow-canvas.md section 7): never a blank canvas.
import { useMemo } from "react";
import FlowCanvas from "../../components/canvas/FlowCanvas";
import { toCanvas } from "../../components/canvas/toCanvas";
import type { Flow } from "../../components/diagram/flow/types";

interface Props {
  flow: Flow;
  onOpen?: (id: string) => void;
  onChosen?: (id: string | null) => void;
}

export default function Picture({ flow, onOpen, onChosen }: Props) {
  // The list is read again now and then: the canvas is made again only when something drawn changed, so the zoom stays.
  const drawn = JSON.stringify(flow);
  const made = useMemo(() => {
    try {
      return { ...toCanvas(JSON.parse(drawn) as Flow), error: "" };
    } catch (e) {
      return { nodes: [], edges: [], error: e instanceof Error ? e.message : String(e) };
    }
  }, [drawn]);
  if (made.error) return <Undrawn reason={made.error} />;
  return <FlowCanvas key={drawn} canvasMode="view" label={flow.title} nodes={made.nodes} edges={made.edges} onOpen={onOpen} onChosen={onChosen} />;
}

export function Undrawn({ reason }: { reason: string }) {
  return (
    <div className="fl-state" role="alert">
      <h3>This workflow cannot be drawn</h3>
      <p>{reason}</p>
    </div>
  );
}
