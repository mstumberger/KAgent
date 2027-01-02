// The places the daemon keeps for the canvases (flow-canvas.md section 10). `null`: the Map.
import { api } from "../../api";
import type { Places } from "../../components/canvas/positions";

/** Whose places: a workflow's by its name, a flow's as `{flow}`, `null` the Map's. */
export type Of = string | { flow: string } | null;

const url = (of: Of) => (of === null ? "/api/flows/map/layout" : typeof of === "string" ? `/api/workflows/${encodeURIComponent(of)}/layout` : `/api/flows/${encodeURIComponent(of.flow)}/layout`);

export const layoutApi = {
  get: (of: Of) => api.get<{ version: 1; nodes: Places }>(url(of)),
  put: (of: Of, nodes: Places) => api.put<{ version: 1; nodes: Places }>(url(of), { version: 1, nodes }),
};

/** One write at a time, in the order they were asked: a late answer must not put an older picture back. */
let last: Promise<unknown> = Promise.resolve();
export function keep(of: Of, nodes: Places, failed: (why: string) => void) {
  last = last.then(() => layoutApi.put(of, nodes)).then(
    () => {},
    (e: unknown) => failed(`The places could not be saved: ${e instanceof Error ? e.message : String(e)}`),
  );
}
