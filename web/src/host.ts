// The window's host (shell.md section 10.12). KAgent's own window is the browser's app window or, when `footprint.windowHost` says so, the
// Tauri host (`kagent-window`). The Tauri host gives the page `window.__TAURI_INTERNALS__`; a browser does not. With it the page draws the
// frame itself (bar, edges, rounded corners on a transparent window) and may call exactly five commands of its window, which the host's
// capability allows for the daemon's origin and nothing else: start dragging, start resizing, minimize, toggle maximize, is maximized.
// Everything else the page does goes to the daemon as before.

type Internals = { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };

const internals = (): Internals | null => {
  const i = (window as unknown as { __TAURI_INTERNALS__?: Internals }).__TAURI_INTERNALS__;
  return i && typeof i.invoke === "function" ? i : null;
};

/** KAgent's own window with the Tauri host: the page draws the frame. A browser tab or the browser's app window: false. */
export const isTauriHost = (): boolean => new URLSearchParams(location.search).has("app") && internals() !== null;

/** The five commands the page may call (the host's capability holds exactly these; host/capability.rs). */
export const HOST_COMMANDS = ["start_dragging", "start_resize_dragging", "minimize", "toggle_maximize", "is_maximized"] as const;
type Command = (typeof HOST_COMMANDS)[number];

const LABEL = "main";
const DIRECTIONS: Record<string, string> = { n: "North", s: "South", e: "East", w: "West", ne: "NorthEast", nw: "NorthWest", se: "SouthEast", sw: "SouthWest" };

function call(cmd: Command, args: Record<string, unknown> = {}): Promise<unknown> {
  const i = internals();
  if (!i) return Promise.reject(new Error("no host"));
  return i.invoke(`plugin:window|${cmd}`, { label: LABEL, ...args });
}

export const hostDrag = () => void call("start_dragging").catch(() => {});
export const hostResize = (edge: string) => void call("start_resize_dragging", { value: DIRECTIONS[edge] ?? "SouthEast" }).catch(() => {});
export const hostMinimize = () => void call("minimize").catch(() => {});
export const hostIsMaximized = (): Promise<boolean> => call("is_maximized").then((v) => v === true, () => false);
export const hostToggleMax = (): Promise<boolean> => call("toggle_maximize").then(hostIsMaximized, () => false);

/** The page's `html` carries the host and whether the window is maximized: the corners are round only while it is not. */
export function markHost(maximized: boolean) {
  const d = document.documentElement.dataset;
  if (isTauriHost()) d.host = "tauri";
  else delete d.host;
  if (maximized) d.maximized = "";
  else delete d.maximized;
}
