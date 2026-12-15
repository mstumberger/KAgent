// The window's page says it painted (shell.md section 10.8): the daemon keeps its window invisible until then (the app window only).
import { api } from "./api";

const isApp = () => new URLSearchParams(location.search).has("app");

/**
 * After the next two frames (the first real paint of what is on the page now), once per call. `layout` names the layout that paint
 * shows (the daemon takes only a ready of the layout it waits for: a late one of the switch before must not open the next); none
 * at the first paint of a window that was just started.
 */
export function postReady(layout?: "compact" | "full" | string) {
  if (!isApp()) return;
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      void api.post("/api/ui/ready", layout ? { layout } : undefined).catch(() => {});
    });
  });
}
