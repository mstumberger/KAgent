// Routes as the daemon reports them (routes.md): the list `GET /api/models` carries for the chooser, the view of
// `GET /api/routes` with the state of each entry, and the rows that stand for a route in the chooser.
import type { PickerModel } from "./picker";

/** The id of the chooser's group that holds the routes (first, above "Recent"). */
export const ROUTES_GROUP = "__routes";

export type RouteJob = "chat" | "vision";

/** A route as `GET /api/models` lists it (`routes`). */
export interface RouteListed {
  ref: string;
  name: string;
  job: RouteJob;
  entries: { model: string; credential: string | null }[];
}

export type EntryState = "ready" | "switched off" | "no key" | "out" | "cooling" | "kept for you";

export interface RouteEntryView {
  model: string;
  credential: string | null;
  providerName: string;
  modelName: string;
  state: EntryState;
  why: string;
  until: string | null;
}

/** A route as `GET /api/routes` gives it. */
export interface RouteView {
  name: string;
  ref: string;
  job: RouteJob;
  entries: RouteEntryView[];
}

/** `provider (credential)` of an entry, as the owner reads it. */
export const entryLabel = (e: { model: string; credential: string | null; providerName?: string; modelName?: string }): string => {
  const model = e.modelName ?? e.model.split("::").slice(1).join("::").replace(/^models\//, "");
  const provider = e.providerName ?? e.model.split("::")[0];
  return `${model} (${provider}${e.credential ? `, ${e.credential}` : ""})`;
};

/** The chooser rows of the routes: a route is a row of the group "Routes", the models behind it named on the row. */
export function routeRows(routes: RouteListed[] | undefined, names: Record<string, string> = {}): PickerModel[] {
  return (routes ?? []).map((r) => ({
    id: r.name,
    name: r.name,
    ref: r.ref,
    providerId: ROUTES_GROUP,
    providerName: "Routes",
    route: { job: r.job, entries: r.entries.map((e) => ({ ...e, providerName: names[e.model.split("::")[0]] })) },
    config: {
      enabled: true,
      contextWindow: 0,
      maxOutputTokens: 0,
      supportsToolCall: true,
      supportsImage: r.job === "vision",
      reasoningLevels: [],
      reasoningPatches: {},
      supportsLive: false,
      liveProtocol: null,
      requestPatch: null,
      roles: ["chat"],
    },
  }));
}

/** The rows a place of this job may offer: the models, with the routes of its job first. */
export function withRoutes(models: PickerModel[], routes: RouteListed[] | undefined, job: RouteJob): PickerModel[] {
  const names = Object.fromEntries(models.map((m) => [m.providerId, m.providerName]));
  return [...routeRows((routes ?? []).filter((r) => r.job === job), names), ...models];
}
