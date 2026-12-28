// The data side of the model chooser (chooser.md section 3): the chips, the search, the grouping by provider and
// the words a row shows. Pure functions, so the component files hold only the screen.
import type { PickerModel } from "../../picker";
import { ROUTES_GROUP } from "../../routes";
import { bareId, contextLabel, priceLabel } from "../../settings/sections/models/present";

export { priceLabel };

export type ChooserModel = PickerModel;

export const CHIPS = [
  { key: "free", label: "Free" },
  { key: "local", label: "Local" },
  { key: "vision", label: "Vision" },
  { key: "tools", label: "Tools" },
  { key: "reasoning", label: "Reasoning" },
  { key: "makes-images", label: "Makes images" },
  { key: "makes-video", label: "Makes video" },
  { key: "makes-music", label: "Makes music" },
] as const;
export type ChipKey = (typeof CHIPS)[number]["key"];

/** The id of the "Recent" entry of the provider column. */
export const RECENT = "__recent";
export { ROUTES_GROUP };

/** What a chip asks of a model. */
export function hasChip(m: ChooserModel, chip: ChipKey): boolean {
  switch (chip) {
    case "free":
      return !!m.free;
    case "local":
      return !!m.local;
    case "vision":
      return m.config.supportsImage;
    case "tools":
      return m.config.supportsToolCall;
    case "reasoning":
      return m.config.reasoningLevels.length > 0;
    case "makes-images":
      return !!m.makes?.includes("image");
    case "makes-video":
      return !!m.makes?.includes("video");
    case "makes-music":
      return makesMusic(m);
  }
}

/** Music (media.md section 9.4): audio and no text out; a chat model that also speaks makes text too, a live voice model is in no list here. */
function makesMusic(m: ChooserModel): boolean {
  return !!m.makes?.includes("audio") && !m.makes.includes("text");
}

/** The words a search term may hit: the model, its provider, and the properties it has. */
function haystack(m: ChooserModel): string {
  const words = [bareId(m.id), m.name, m.providerName, m.providerId];
  if (m.route) words.push("route", "routes");
  if (m.free) words.push("free");
  if (m.local) words.push("local");
  if (m.config.supportsImage) words.push("vision", "image", "images");
  if (m.config.supportsToolCall) words.push("tools");
  if (m.config.reasoningLevels.length) words.push("reasoning", ...m.config.reasoningLevels);
  if (m.makes?.includes("image")) words.push("makes", "images", "picture");
  if (m.makes?.includes("video")) words.push("makes", "video", "film");
  if (makesMusic(m)) words.push("makes", "music", "song");
  if (m.decision) words.push("decision");
  words.push(...(m.tags ?? []));
  return words.join(" ").toLowerCase();
}

/** Every space-separated term is in the model's words, and every chip that is on fits. */
export function matches(m: ChooserModel, query: string, chips: ReadonlySet<ChipKey>): boolean {
  for (const chip of chips) if (!hasChip(m, chip)) return false;
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return true;
  const hay = haystack(m);
  return terms.every((t) => hay.includes(t));
}

export interface Group {
  id: string;
  name: string;
  local: boolean;
  /** Every model shown is free. */
  free: boolean;
  models: ChooserModel[];
}

/** The provider column: "Recent" first when it has models, then the providers in the order of the list; only models that match. */
export function groupsOf(models: ChooserModel[], query: string, chips: ReadonlySet<ChipKey>, recent: string[]): Group[] {
  const shown = models.filter((m) => matches(m, query, chips));
  const out: Group[] = [];
  for (const m of shown) {
    let g = out.find((x) => x.id === m.providerId);
    if (!g) {
      g = { id: m.providerId, name: m.providerName, local: !!m.local, free: true, models: [] };
      out.push(g);
    }
    g.models.push(m);
    if (!m.free) g.free = false;
  }
  const kept = recent.map((ref) => shown.find((m) => m.ref === ref)).filter((m): m is ChooserModel => !!m);
  if (kept.length) out.unshift({ id: RECENT, name: "Recent", local: false, free: false, models: kept });
  // The routes are the first group (routes.md section 9): a route is not a provider and has no limits ring.
  const routes = out.findIndex((g) => g.id === ROUTES_GROUP);
  if (routes > 0) out.unshift(...out.splice(routes, 1));
  return out;
}

/** The id as the owner reads it. */
export const modelLabel = (m: ChooserModel): string => bareId(m.id);

export { contextLabel };

/** The chips a list offers: a "Makes ..." chip only where some model of the list makes that (a list of chat models never does). */
export function chipsFor(models: ChooserModel[]): typeof CHIPS[number][] {
  return CHIPS.filter((c) => !c.key.startsWith("makes-") || models.some((m) => hasChip(m, c.key)));
}
