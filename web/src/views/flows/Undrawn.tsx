// The reason a workflow or a flow cannot be drawn (flow-canvas.md section 7): never a blank canvas.
export default function Undrawn({ reason, what = "workflow" }: { reason: string; what?: "workflow" | "flow" }) {
  return (
    <div className="fl-state" role="alert">
      <h3>This {what} cannot be drawn</h3>
      <p>{reason}</p>
    </div>
  );
}
