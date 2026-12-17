// Invisible resize handles on every edge and corner of KAgent's frameless widget (the daemon resizes the X11
// window in its own process while the pointer is held). The main window has the system frame and none of these.
import { isAppWindow, startResize } from "../frame";

const EDGES = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];

export default function ResizeEdges() {
  if (!isAppWindow()) return null;
  return (
    <>
      {EDGES.map((e) => (
        <div key={e} className={`rz rz-${e}`} onPointerDown={(ev) => startResize(ev, e)} aria-hidden="true" />
      ))}
    </>
  );
}
