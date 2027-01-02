// The places the daemon keeps for the canvases (flow-canvas.md section 10). `null`: the Map.
import { api } from "../../api";
import type { Places } from "../../components/canvas/positions";

const url = (name: string | null) => (name === null ? "/api/flows/map/layout" : `/api/workflows/${encodeURIComponent(name)}/layout`);

export const layoutApi = {
  get: (name: string | null) => api.get<{ version: 1; nodes: Places }>(url(name)),
  put: (name: string | null, nodes: Places) => api.put<{ version: 1; nodes: Places }>(url(name), { version: 1, nodes }),
};

/** One write at a time, in the order they were asked: a late answer must not put an older picture back. */
let last: Promise<unknown> = Promise.resolve();
export function keep(name: string | null, nodes: Places, failed: (why: string) => void) {
  last = last.then(() => layoutApi.put(name, nodes)).then(
    () => {},
    (e: unknown) => failed(`The places could not be saved: ${e instanceof Error ? e.message : String(e)}`),
  );
}
