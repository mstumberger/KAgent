// The daemon's matrix as inline SVG: dark modules on white in every skin, with the quiet zone of four modules a scanner needs. It holds
// the pairing code: it is drawn here and nowhere else, and it has no text a page snapshot could read.
import type { QrMatrix } from "./api";

const QUIET = 4;
/** The widest the picture is drawn, in CSS pixels; a whole number of pixels per module keeps the edges sharp. */
const WIDEST = 420;

export default function QrCode({ qr }: { qr: QrMatrix }) {
  const side = qr.size + 2 * QUIET;
  let path = "";
  qr.rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x++) if (row[x] === "1") path += `M${x + QUIET} ${y + QUIET}h1v1h-1z`;
  });
  return (
    <svg className="remote-qr" role="img" aria-label="QR code for pairing a phone" data-modules={qr.size} viewBox={`0 0 ${side} ${side}`} width={side * Math.max(1, Math.floor(WIDEST / side))} shapeRendering="crispEdges">
      <rect width={side} height={side} fill="#fff" />
      <path d={path} fill="#000" />
    </svg>
  );
}
