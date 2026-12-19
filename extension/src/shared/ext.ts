// The one place the browser's extension API is chosen (docs/specs/extension.md section 12.4). Firefox defines `browser` (and `chrome` for what
// is compatible); Chrome and Brave define `chrome`. In Manifest V3 both return promises, so nothing else differs for the calls this extension
// makes. No polyfill. Every other file uses `ext` and `selfId()`, never `chrome.` (a test greps the sources).

/** The API namespace of a global object: `browser` when it has one with a `runtime`, else `chrome`. */
export function pick(g: { browser?: unknown; chrome?: unknown }): typeof chrome {
  const b = g.browser as typeof chrome | undefined;
  if (b && typeof b === "object" && b.runtime) return b;
  const c = g.chrome as typeof chrome | undefined;
  if (c && typeof c === "object" && c.runtime) return c;
  throw new Error("no extension API in this context");
}

export const ext: typeof chrome = pick(globalThis as { browser?: unknown; chrome?: unknown });

/** The extension's own id as its origin shows it, which is what the daemon checks (section 12.2): the host of `runtime.getURL("")`.
 * Chrome: the 32-letter id (`runtime.id` too). Firefox: the random UUID of `moz-extension://<uuid>/` (`runtime.id` is the add-on ID there). */
export function selfId(api: typeof chrome = ext): string {
  return new URL(api.runtime.getURL("")).host;
}
