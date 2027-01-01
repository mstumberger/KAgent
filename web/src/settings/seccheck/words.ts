// The daemon's words as the owner reads them: plain words, no codes. What has no better word stays as it is.
import type { BadgeTone } from "../ui";
import type { Check, Kind, Target } from "./api";

export const KIND: Record<Kind, string> = { repo: "Code folder", site: "Website", server: "Server" };

export const PROOF: Record<Target["proof"]["state"], { word: string; tone: BadgeTone }> = {
  unproven: { word: "Not proven yet", tone: "caution" },
  proven: { word: "Proven yours", tone: "ok" },
  lapsed: { word: "Proof has run out", tone: "warn" },
};

/** An outcome is a word; only a failure or a skip is coloured, and none looks like a pass. */
export const OUTCOME: Record<string, { word: string; tone: BadgeTone }> = {
  running: { word: "Running", tone: "accent" },
  ran: { word: "Ran to the end", tone: "neutral" },
  skipped: { word: "Skipped", tone: "warn" },
  failed: { word: "Failed", tone: "bad" },
};

export const SEVERITY: Record<string, { word: string; tone: BadgeTone }> = {
  high: { word: "High", tone: "bad" },
  medium: { word: "Medium", tone: "warn" },
  low: { word: "Low", tone: "caution" },
  info: { word: "For information", tone: "neutral" },
};

/** What a retest said; none of them looks like a promise. */
export const RETEST: Record<string, { word: string; tone: BadgeTone }> = {
  gone: { word: "Not found any more", tone: "ok" },
  still_there: { word: "Still there", tone: "bad" },
  not_checked: { word: "Not checked", tone: "warn" },
};

export const day = (at: number) => new Date(at * 1000).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
export const moment = (at: number) => new Date(at * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
export const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
/** The deep audit is not in the list of checks: it has a box of its own. */
const DEEP: Record<string, string> = { "deep-audit": "Deep audit", "deep-audit-retest": "Deep audit, one finding again" };
export const checkTitle = (checks: Check[], id: string) => checks.find((c) => c.id === id)?.title ?? DEEP[id] ?? id;
