// The Time view's pure parts (time-tracker.md section 12.5): times of a day file, slots, planned rows made from blocks, checks.
// Nothing here talks to the daemon.

/** A row of a day file, as the daemon sends it. Fields the view does not know come back unchanged (they are in `rest`). */
export interface Row {
  start: string;
  end: string;
  issue: string;
  comment: string;
  estimated: boolean;
  evidence: unknown;
  worklogId?: string | number | null;
  [other: string]: unknown;
}

// 24:00 is an end only: the next midnight (time-tracker.md section 13.3).
const TIME = /^(([01]?\d|2[0-3]):[0-5]\d|24:00)$/;
const KEY = /^[A-Za-z][A-Za-z0-9]{1,9}-\d{1,6}$/;

export const isKey = (k: string) => KEY.test(k.trim());
export const isLogged = (r: Row) => r.worklogId !== undefined && r.worklogId !== null && r.worklogId !== "";

/** Minutes after midnight, or null. */
export function toMin(t: string): number | null {
  const s = t.trim();
  if (!TIME.test(s)) return null;
  const [h, m] = s.split(":").map(Number);
  return h * 60 + m;
}

export function fromMin(m: number): string {
  const c = Math.max(0, Math.min(24 * 60 - 1, Math.round(m)));
  return `${String(Math.floor(c / 60)).padStart(2, "0")}:${String(c % 60).padStart(2, "0")}`;
}

/** Seconds of a row; 0 when it is not a valid span. */
export function rowSeconds(r: Row): number {
  const [s, e] = [toMin(r.start), toMin(r.end)];
  return s !== null && e !== null && e > s ? (e - s) * 60 : 0;
}

export function hours(seconds: number): string {
  return (Math.round(seconds / 36) / 100).toFixed(2);
}

const two = (n: number) => String(n).padStart(2, "0");

/** The local date of a unix time, `YYYY-MM-DD`. */
export function localDate(unix: number): string {
  const d = new Date(unix * 1000);
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

export function today(): string {
  return localDate(Date.now() / 1000);
}

/** `YYYY-MM-DD` plus `days`. */
export function addDays(date: string, days: number): string {
  const [y, m, d] = date.split("-").map(Number);
  const t = new Date(y, m - 1, d + days);
  return `${t.getFullYear()}-${two(t.getMonth() + 1)}-${two(t.getDate())}`;
}

export const monthOf = (date: string) => date.slice(0, 7);

export function addMonths(month: string, n: number): string {
  const [y, m] = month.split("-").map(Number);
  const t = new Date(y, m - 1 + n, 1);
  return `${t.getFullYear()}-${two(t.getMonth() + 1)}`;
}

export function dayName(date: string): string {
  const [y, m, d] = date.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
}

export function monthName(month: string): string {
  const [y, m] = month.split("-").map(Number);
  return new Date(y, m - 1, 1).toLocaleDateString([], { month: "long", year: "numeric" });
}

/** A planned row for a recorded block: start and length rounded to slots, on the block's own day. */
export function blockToRow(b: { start: number; end: number; ticket?: string | null; roundedSeconds?: number }, slotMin: number): Row | null {
  if (!b.ticket) return null;
  const d = new Date(b.start * 1000);
  const startMin = d.getHours() * 60 + d.getMinutes();
  const slot = Math.max(1, slotMin);
  const start = Math.round(startMin / slot) * slot;
  // The length is rounded by the daemon (one place for the rule); a block without its answer keeps its own length.
  const len = (b.roundedSeconds ?? b.end - b.start) / 60;
  const end = Math.min(24 * 60 - 1, start + len);
  if (end <= start) return null;
  return { start: fromMin(start), end: fromMin(end), issue: b.ticket, comment: "", estimated: false, evidence: "KAgent tracker" };
}

/** What stops a save: the first problem, in the owner's words. */
export function problem(rows: Row[]): string | null {
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i];
    if (isLogged(r)) continue;
    if (!isKey(r.issue)) return `Row ${i + 1}: the ticket is a key like KA-31.`;
    const [s, e] = [toMin(r.start), toMin(r.end)];
    if (s === null || e === null) return `Row ${i + 1}: start and end are times like 09:30.`;
    if (e <= s) return `Row ${i + 1}: the end is after the start.`;
    if (r.comment.length > 2000) return `Row ${i + 1}: the comment is too long (2000 characters).`;
  }
  return rows.length > 100 ? "At most 100 rows a day." : null;
}

/** Row numbers (1-based) that overlap the one before them in time order. */
export function overlapping(rows: Row[]): number[] {
  const spans = rows.map((r, i) => ({ i, s: toMin(r.start), e: toMin(r.end) })).filter((x): x is { i: number; s: number; e: number } => x.s !== null && x.e !== null && x.e > x.s);
  spans.sort((a, b) => a.s - b.s);
  const out: number[] = [];
  for (let k = 1; k < spans.length; k++) if (spans[k].s < spans[k - 1].e) out.push(spans[k].i + 1);
  return out.sort((a, b) => a - b);
}

/** Where a row stands against Jira (time-tracker.md section 13.5). `jira` is what Jira has for the day, null when it could not be read. */
export type RowState = "proposed" | "logged" | "changed" | "missing";

export function rowState(r: Row, jira: { id: string; issue: string; start: number; seconds: number; comment: string }[] | null): RowState {
  if (!isLogged(r)) return "proposed";
  if (!jira) return "logged";
  const w = jira.find((x) => String(x.id) === String(r.worklogId));
  if (!w) return "missing";
  const d = new Date(w.start * 1000);
  const same = w.issue === r.issue && d.getHours() * 60 + d.getMinutes() === toMin(r.start) && w.seconds === rowSeconds(r) && w.comment.trim() === r.comment.trim();
  return same ? "logged" : "changed";
}

/** The worklog id of a row as text. */
export const idOf = (r: Row) => (isLogged(r) ? String(r.worklogId) : undefined);

/** The elapsed seconds of a row on `date` (time-tracker.md section 13.3): what Jira gets and the cap counts. The browser's local time, so on
 * the day the clock goes back 01:00 to 04:00 is 4 h; an end of 24:00 is the next midnight. 0 when it is not a span. */
export function elapsed(date: string, r: Row): number {
  const at = (t: string, end: boolean): number => {
    if (end && t.trim() === "24:00") {
      const d = new Date(`${date}T00:00`);
      d.setDate(d.getDate() + 1);
      return d.getTime();
    }
    return /^\d{2}:\d{2}$/.test(t.trim()) ? new Date(`${date}T${t.trim()}`).getTime() : NaN;
  };
  const [s, e] = [at(r.start, false), at(r.end, true)];
  return Number.isNaN(s) || Number.isNaN(e) || e <= s ? 0 : Math.round((e - s) / 1000);
}
