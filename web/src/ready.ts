// The window's page says it painted (shell.md section 10.8): the daemon keeps its window invisible until then (the app window only).
import { api } from "./api";

const isApp = () => new URLSearchParams(location.search).has("app");

/** After the next two frames (the first real paint of what is on the page now), once per call. */
export function postReady() {
  if (!isApp()) return;
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      void api.post("/api/ui/ready").catch(() => {});
    });
  });
}
