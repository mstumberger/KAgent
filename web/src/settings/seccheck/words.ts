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

export const day = (at: number) => new Date(at * 1000).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
export const moment = (at: number) => new Date(at * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
export const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
export const checkTitle = (checks: Check[], id: string) => checks.find((c) => c.id === id)?.title ?? id;

/** The daemon's last line of "Not checked" names build stages; this is the same fact for the owner. */
const NOT_BUILT = "no stage has built a check of the contents and history of files, of packages, of sites or of servers yet";

/** A line of `notChecked` with the target's name in place of its id and the check's title in place of its id. */
export function notCheckedLine(line: string, targets: Target[], checks: Check[]): string {
  if (line === NOT_BUILT) return "Not built yet: checks of what is inside files and their history, of packages, of websites and of servers.";
  const t = targets.find((x) => line.startsWith(`${x.id} `));
  if (!t) return line;
  let rest = line.slice(line.indexOf("): ") + 3);
  const word = /^([a-z]+) (skipped|failed)$/.exec(rest);
  if (word) rest = `the check "${checkTitle(checks, word[1])}" ${word[2] === "failed" ? "failed" : "was skipped"}`;
  if (rest === "no complete run") rest = "no check has run to the end";
  return `${t.label}: ${rest}`;
}
