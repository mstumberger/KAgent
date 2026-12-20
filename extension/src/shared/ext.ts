// The one place the browser's extension API is chosen (docs/specs/extension.md section 12.4). The choice is made when the extension is BUILT:
// build.mjs defines `__BROWSER__` ("chrome" or "firefox") and the bundler keeps only that branch. Nothing is guessed at run time from globals:
// in a Chrome or Brave content script a page's named elements (`<form id="browser">`) show on `window`, so a page could stand in for a
// `browser` global; the Chrome build never reads one. In Manifest V3 both namespaces return promises, so nothing else differs for the calls this
// extension makes. No polyfill. Every other file uses `ext` and `selfId()`, never `chrome.` (a test greps the sources).

declare const __BROWSER__: "chrome" | "firefox";
/** Firefox's own namespace (the same shape as `chrome` for what this extension calls). */
declare const browser: typeof chrome;

export const ext: typeof chrome = __BROWSER__ === "firefox" ? browser : chrome;

/** The extension's own id as its origin shows it, which is what the daemon checks (section 12.2): the host of `runtime.getURL("")`.
 * Chrome: the 32-letter id (`runtime.id` too). Firefox: the random UUID of `moz-extension://<uuid>/` (`runtime.id` is the add-on ID there). */
export function selfId(api: typeof chrome = ext): string {
  return new URL(api.runtime.getURL("")).host;
}
