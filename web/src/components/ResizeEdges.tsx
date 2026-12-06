// Invisible resize handles on every edge and corner of KAgent's frameless window, the widget and the main window alike (the daemon
// resizes the X11 window in its own process while the pointer is held; shell.md sections 10.3, 10.9). Not drawn while maximized.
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
