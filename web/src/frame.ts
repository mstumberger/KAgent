// The frameless window's chrome (shell.md sections 10.3, 10.9): the widget's top and the main window's bar drag it, the edges
// resize it. The daemon moves the real X11 window in its own process (POST /api/ui/frame): the page only says start/stop, the
// daemon follows the real pointer (browser screen coordinates do not match X11 on multi-monitor setups).
import type React from "react";
import { api } from "./api";
import { hostDrag, hostResize, isTauriHost } from "./host";

export const isAppWindow = () => new URLSearchParams(location.search).has("app");

// Element, not HTMLElement: clicks on an icon land on its <svg>/<path>, which are SVG
// elements; treating them as drag handles captured the pointer and ate the click.
const interactive = (t: EventTarget | null) => t instanceof Element && !!t.closest("button, select, input, textarea, a, label, [data-nodrag]");

/** Follow the pointer in the daemon (X11 coordinates) until the button is released. */
function daemonDrag(e: React.PointerEvent<HTMLElement>, kind: string) {
  const el = e.currentTarget;
  el.setPointerCapture(e.pointerId);
  void api.post("/api/ui/frame", { drag: kind });
  const up = () => {
    void api.post("/api/ui/frame", { drag: "stop" });
    el.removeEventListener("pointerup", up);
    el.removeEventListener("pointercancel", up);
    el.removeEventListener("lostpointercapture", up);
  };
  el.addEventListener("pointerup", up);
  el.addEventListener("pointercancel", up);
  el.addEventListener("lostpointercapture", up);
}

// A pointer down within this many ms of the last one is the second press of a double click: it starts no drag (Chrome gives
// `pointerdown` a `detail` of 0, so the click count cannot tell; the double click maximizes the main window, shell.md section 10.9).
const DOUBLE_MS = 400;
let lastDown = -Infinity;

/** onPointerDown for the widget's top and the main window's bar. With the Tauri host the window manager moves the window (the host's
 *  start_dragging) and the second press of a double click calls `onDouble` (the bar maximizes), as the drag would swallow the dblclick. */
export function startDrag(e: React.PointerEvent<HTMLElement>, onDouble?: () => void) {
  if (!isAppWindow() || e.button !== 0 || interactive(e.target)) return;
  const second = e.timeStamp - lastDown < DOUBLE_MS;
  lastDown = e.timeStamp;
  if (isTauriHost()) {
    if (second || e.detail > 1) onDouble?.();
    else hostDrag();
    return;
  }
  if (second || e.detail > 1) return;
  daemonDrag(e, "move");
}

/** onPointerDown for a resize edge or corner (`edge`: n, s, e, w, ne, nw, se, sw). */
export function startResize(e: React.PointerEvent<HTMLElement>, edge = "se") {
  if (!isAppWindow() || e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  if (isTauriHost()) hostResize(edge);
  else daemonDrag(e, `resize:${edge}` as "resize");
}

