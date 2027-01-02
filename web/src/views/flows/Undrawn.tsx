// The reason a workflow cannot be drawn (flow-canvas.md section 7): never a blank canvas.
export default function Undrawn({ reason }: { reason: string }) {
  return (
    <div className="fl-state" role="alert">
      <h3>This workflow cannot be drawn</h3>
      <p>{reason}</p>
    </div>
  );
}
