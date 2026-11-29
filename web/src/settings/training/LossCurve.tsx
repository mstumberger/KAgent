// The loss curve of a training run as plain SVG (training.md section 15): the steps along, the loss up; no library.
import type { RunView } from "./api";

const W = 560;
const H = 160;
const PAD = { l: 38, r: 10, t: 10, b: 22 };

export default function LossCurve({ points, total }: { points: RunView["loss"]; total: number }) {
  const pts = points.filter((p): p is { step: number; loss: number } => typeof p.loss === "number" && Number.isFinite(p.loss));
  if (pts.length === 0) return <p className="hint tr-nocurve">The loss curve appears once the training has logged its first steps.</p>;
  const maxStep = Math.max(total, pts[pts.length - 1].step, 1);
  const maxLoss = Math.max(...pts.map((p) => p.loss)) * 1.05 || 1;
  const x = (s: number) => PAD.l + ((W - PAD.l - PAD.r) * s) / maxStep;
  const y = (l: number) => PAD.t + (H - PAD.t - PAD.b) * (1 - l / maxLoss);
  const d = pts.map((p, i) => `${i === 0 ? "M" : "L"}${x(p.step).toFixed(1)} ${y(p.loss).toFixed(1)}`).join(" ");
  const last = pts[pts.length - 1];
  return (
    <svg className="tr-curve" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Training loss: ${pts[0].loss.toFixed(2)} at the start, ${last.loss.toFixed(2)} at step ${last.step}`} data-points={pts.length}>
      <line x1={PAD.l} y1={H - PAD.b} x2={W - PAD.r} y2={H - PAD.b} className="tr-axis" />
      <line x1={PAD.l} y1={PAD.t} x2={PAD.l} y2={H - PAD.b} className="tr-axis" />
      <text x={PAD.l - 6} y={PAD.t + 8} textAnchor="end" className="tr-tick">{maxLoss.toFixed(1)}</text>
      <text x={PAD.l - 6} y={H - PAD.b} textAnchor="end" className="tr-tick">0</text>
      <text x={PAD.l} y={H - 6} className="tr-tick">0</text>
      <text x={W - PAD.r} y={H - 6} textAnchor="end" className="tr-tick">step {maxStep}</text>
      <path d={d} className="tr-line" fill="none" />
      <circle cx={x(last.step)} cy={y(last.loss)} r={3.5} className="tr-dot" />
    </svg>
  );
}
