// The rules of the tags dialog (models.md section 14.0), without the page: what is shown, what is not, and what a save sends.
import type { ModelRow } from "../../../api";

/** The most tags of the owner's own on a model (the daemon refuses more). */
export const MAX_OWN = 8;
export const TAG_RULE = "A tag is 1 to 24 characters: letters a-z, digits, hyphen, underscore and dot.";

export interface TagsDraft {
  shown: string[];
  hidden: string[];
  listed: string[];
  auto: string[];
}

/** The tag as the daemon keeps it, or null when it is none. */
export function cleanTag(text: string): string | null {
  const tag = text.trim().toLowerCase().replace(/\s+/g, "-");
  return /^[a-z0-9._-]{1,24}$/.test(tag) ? tag : null;
}

export function draftOfTags(m: ModelRow, known: string[]): TagsDraft {
  const shown = m.tags ?? [];
  const off = [...(m.hiddenTags ?? []), ...known].filter((t, i, all) => !shown.includes(t) && all.indexOf(t) === i);
  return { shown, hidden: off, listed: m.listedTags ?? [], auto: m.autoTags ?? [] };
}

/** The tags in "Shown" that neither the list nor KAgent gives. */
const ownOf = (d: TagsDraft) => d.shown.filter((t) => !d.listed.includes(t) && !d.auto.includes(t));

export function moveTag(d: TagsDraft, tag: string, to: "shown" | "hidden"): { draft: TagsDraft; error?: string } {
  if (d[to].includes(tag)) return { draft: d };
  const from = to === "shown" ? "hidden" : "shown";
  const draft = { ...d, [from]: d[from].filter((t) => t !== tag), [to]: [...d[to], tag] };
  return ownOf(draft).length > MAX_OWN ? { draft: d, error: `At most ${MAX_OWN} tags of your own: take one off first.` } : { draft };
}

/** What the save sends: the owner's own tags, and the given ones that are taken off. */
export function bodyOf(d: TagsDraft): { ownTags: string[]; hiddenTags: string[] } {
  const given = [...d.listed, ...d.auto];
  return { ownTags: ownOf(d), hiddenTags: d.hidden.filter((t) => given.includes(t)).slice(0, MAX_OWN) };
}
