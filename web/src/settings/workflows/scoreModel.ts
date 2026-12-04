// The words of the scorecard (workflows.md sections 18.2 and 18.3). Nothing here judges: a sum is divided by the rows it comes from, and the
// rows are said beside every number. Nothing reads the DOM.
import type { ScoreGroup } from "./api";

/** `7 of 9`. */
export const of = (n: number, total: number) => `${n} of ${total}`;

/** A mean with the rows it is over: `2.4 per task`. */
export const per = (sum: number, rows: number, unit: string) => (rows === 0 ? "none" : `${(sum / rows).toFixed(1)} per ${unit}`);

/** A sum that some rows did not report: the mean is over the rows that did, and the page says how many. */
export function reported(sum: number | null, rows: number, tasks: number, unit = "task"): string {
  if (sum === null || rows === 0) return "not reported";
  return `${(sum / rows).toFixed(rows > 0 && sum / rows < 10 ? 1 : 0)} per ${unit}, over ${of(rows, tasks)} reported`;
}

export function tokens(g: ScoreGroup): number | null {
  return g.inputTokens === null && g.outputTokens === null ? null : (g.inputTokens ?? 0) + (g.outputTokens ?? 0);
}

export const minutes = (seconds: number, rows: number) => (rows === 0 ? "none" : `${(seconds / 60 / rows).toFixed(1)} min per task`);

/** The name of a group: the worker, and the model or "the profile's own". */
export const modelWord = (m: string) => (m === "" ? "the profile's model" : m);

export const SINGULAR: Record<ScoreGroup["role"], string> = { planner: "plan", implementer: "task", reviewer: "task" };
export const unitOf = (g: ScoreGroup) => `${g.tasks} ${SINGULAR[g.role]}${g.tasks === 1 ? "" : "s"}`;

export function since(unix: number | null): string {
  return unix === null ? "" : new Date(unix * 1000).toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" });
}
