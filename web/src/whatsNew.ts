// What is new (whats-new.md section 7): the list the daemon serves (`GET /api/whats-new`) and the rules the page holds again.
// The list is repository text and DATA: a string that fails `isPlain` is shown as plain text, never through the markdown renderer
// (which would draw a link or a widget), and a picture is drawn only from the shipped set by a validated name.
import { api } from "./api";

export interface WhatsNewFeature {
  id: string;
  area: string;
  title: string;
  text: string;
  steps: string[];
  pictures: string[];
  notTried: boolean;
}
export interface WhatsNewLine {
  area: string;
  text: string;
  notTried: boolean;
}
export interface WhatsNewVersion {
  version: string;
  summaries: { area: string; text: string }[];
  features: WhatsNewFeature[];
  lines: WhatsNewLine[];
}
export interface WhatsNew {
  installed: string;
  versions: WhatsNewVersion[];
}

/** Control and invisible characters as code point ranges: the same table as `REFUSED_RANGES` of the daemon and the generator. */
const REFUSED = /[\u0000-\u001f\u007f-\u009f\u00ad\u0600-\u0605\u061c\u06dd\u070f\u180e\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff\ufff9-\ufffb\u{e0000}-\u{e007f}]/u;

/** The structural rule of the daemon (`whats_new::refusal`) and the generator: no markup, link, widget, remote address, invisible character or line break. */
export function isPlain(text: unknown): text is string {
  if (typeof text !== "string" || text.trim() === "") return false;
  if (/[`<\u2014]/.test(text) || text.includes("![") || text.includes("](")) return false;
  if (text.toLowerCase().includes("http") || text.startsWith("::")) return false;
  return !REFUSED.test(text);
}

const PICTURE = /^[a-z0-9-]{1,64}$/;

/** The address of a picture of the shipped set, or null for a name that is not one (the path is built here, never taken from the list). */
export function pictureUrl(name: unknown, featureId: unknown): string | null {
  if (typeof name !== "string" || typeof featureId !== "string") return null;
  return PICTURE.test(name) && name.startsWith(featureId) ? `/whats-new/${name}.png` : null;
}

export async function readWhatsNew(): Promise<WhatsNew> {
  return api.get<WhatsNew>("/api/whats-new");
}
