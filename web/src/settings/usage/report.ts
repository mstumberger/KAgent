// The reports of the Usage page (usage.md section 13): the ranges, the rows of `GET /api/usage/report` grouped for the chart and the
// table, and the export of the table as shown (CSV and JSON), written by the browser.

export const SOURCES = ["chat", "voice", "subagent", "task", "other"] as const;
export type Source = (typeof SOURCES)[number];
export const SOURCE_LABEL: Record<Source, string> = { chat: "Chat", voice: "Voice", subagent: "Subagents", task: "Tasks", other: "Other" };

/** A round number above `max` for the top of the axis: 1, 2, 5 times a power of ten. */
export function niceMax(max: number): number {
  if (max <= 0) return 1;
  const p = 10 ** Math.floor(Math.log10(max));
  return [1, 2, 5, 10].map((m) => m * p).find((v) => v >= max) ?? 10 * p;
}

/** One row of the report: a day, an account, a model and a source. */
export interface ReportRow {
  day: string;
  provider: string;
  providerName: string;
  model: string;
  source: Source;
  requests: number;
  inputTokens: number;
  outputTokens: number;
  costUsd: number | null;
  /** The cost in the row's own currency (spend.md section 2.2); absent from a daemon of before, which has `costUsd` only. */
  cost?: number | null;
  currency?: string;
  /** Requests whose cost is an estimate from a price, and requests with no price (spend.md section 2.2); absent from a daemon of before. */
  estimated?: number;
  unpriced?: number;
}

/** A live voice session of a day whose usage the live API did not report (usage.md section 14): it ran, its cost is unknown. */
export interface LiveNotReported {
  day: string;
  session: string;
  provider: string;
  providerName: string;
  model: string;
  seconds: number;
}

/** `95` is "1 min 35 s". */
export function duration(seconds: number): string {
  const m = Math.floor(seconds / 60);
  return m === 0 ? `${seconds} s` : `${m} min ${seconds % 60} s`;
}

export type RangeKind = "today" | "7d" | "30d" | "month";

export interface Range {
  from: string;
  to: string;
  /** Every day of the range, oldest first (`YYYY-MM-DD`, the machine's local days). */
  days: string[];
}

const pad = (n: number) => String(n).padStart(2, "0");

/** `YYYY-MM-DD` of a date in the machine's local time. */
export const isoDay = (d: Date): string => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

const dayOf = (iso: string): Date => new Date(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10)));

function span(from: Date, to: Date): Range {
  const days: string[] = [];
  for (const d = new Date(from); d <= to; d.setDate(d.getDate() + 1)) days.push(isoDay(d));
  return { from: days[0], to: days[days.length - 1], days };
}

/** Today, the last 7 days or 30 days (up to and including today), or a month `YYYY-MM` (up to today for the current one). */
export function rangeOf(kind: RangeKind, today: Date, month?: string): Range {
  const back = (n: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() - n);
  const end = new Date(today.getFullYear(), today.getMonth(), today.getDate());
  if (kind === "today") return span(end, end);
  if (kind === "7d") return span(back(6), end);
  if (kind === "30d") return span(back(29), end);
  const [y, m] = (month ?? isoDay(today).slice(0, 7)).split("-").map(Number);
  const last = new Date(y, m, 0);
  return span(new Date(y, m - 1, 1), last > end ? end : last);
}

/** The last 13 months, the current one first: what the picker offers (the counters are kept for 13 months). */
export function monthOptions(today: Date): { value: string; label: string }[] {
  return Array.from({ length: 13 }, (_, i) => {
    const d = new Date(today.getFullYear(), today.getMonth() - i, 1);
    return { value: `${d.getFullYear()}-${pad(d.getMonth() + 1)}`, label: d.toLocaleDateString("en-US", { month: "long", year: "numeric" }) };
  });
}

/** `Nov 23 to Nov 29` (one day: `Nov 29`). */
export function rangeWords(r: Range): string {
  const f = (iso: string) => dayOf(iso).toLocaleDateString("en-US", { month: "short", day: "numeric" });
  return r.from === r.to ? f(r.from) : `${f(r.from)} to ${f(r.to)}`;
}

/** A row of the table: one provider (account) and model over the range. */
export interface TableRow {
  provider: string;
  model: string;
  requests: number;
  inputTokens: number;
  outputTokens: number;
  costUsd: number | null;
  /** Requests whose cost is an estimate, and requests whose cost is unknown. */
  estimated: number;
  unpriced: number;
  /** Requests by who used it. */
  by: Record<Source, number>;
}

const zero = (): Record<Source, number> => ({ chat: 0, voice: 0, subagent: 0, task: 0, other: 0 });

/** The table: one row for each provider and model, the busiest first (then by name). A cost is the sum of those the answers reported, none when none did. */
export function tableOf(rows: ReportRow[]): TableRow[] {
  const by = new Map<string, TableRow>();
  for (const r of rows) {
    const key = `${r.providerName}\u0000${r.model}`;
    let t = by.get(key);
    if (!t) by.set(key, (t = { provider: r.providerName, model: r.model, requests: 0, inputTokens: 0, outputTokens: 0, costUsd: null, estimated: 0, unpriced: 0, by: zero() }));
    t.estimated += r.estimated ?? 0;
    t.unpriced += r.unpriced ?? 0;
    t.requests += r.requests;
    t.inputTokens += r.inputTokens;
    t.outputTokens += r.outputTokens;
    if (r.costUsd !== null) t.costUsd = (t.costUsd ?? 0) + r.costUsd;
    t.by[r.source] += r.requests;
  }
  return [...by.values()].sort((a, b) => b.requests - a.requests || a.provider.localeCompare(b.provider) || a.model.localeCompare(b.model));
}

export function totalsOf(table: TableRow[]): TableRow {
  const sum: TableRow = { provider: "Total", model: "", requests: 0, inputTokens: 0, outputTokens: 0, costUsd: null, estimated: 0, unpriced: 0, by: zero() };
  for (const t of table) {
    sum.estimated += t.estimated;
    sum.unpriced += t.unpriced;
    sum.requests += t.requests;
    sum.inputTokens += t.inputTokens;
    sum.outputTokens += t.outputTokens;
    if (t.costUsd !== null) sum.costUsd = (sum.costUsd ?? 0) + t.costUsd;
    for (const s of SOURCES) sum.by[s] += t.by[s];
  }
  return sum;
}

export type Metric = "requests" | "tokens" | "cost";

/** A row's cost in its own currency, or null when no request of it has a known cost. */
export const amountOf = (r: ReportRow): number | null => (r.cost !== undefined ? r.cost : r.costUsd);

/** The currency of a row's cost. A free request of a local model has none. */
export function currencyOf(r: ReportRow): string {
  if (amountOf(r) === null) return "";
  return r.currency !== undefined ? r.currency : "USD";
}

/** What was spent in one currency, and whether a part of it is an estimate from a price. */
export interface Spent {
  currency: string;
  amount: number;
  estimated: boolean;
}

/** The sums of the costs, one for each currency (in name order). Amounts of different currencies are never added. */
export function spentOf(rows: ReportRow[]): Spent[] {
  const by = new Map<string, Spent>();
  for (const r of rows) {
    const currency = currencyOf(r);
    if (!currency) continue;
    let s = by.get(currency);
    if (!s) by.set(currency, (s = { currency, amount: 0, estimated: false }));
    s.amount += amountOf(r) ?? 0;
    if ((r.estimated ?? 0) > 0) s.estimated = true;
  }
  return [...by.values()].sort((a, b) => a.currency.localeCompare(b.currency));
}

/** Two decimals, below a cent `<$0.01` (usage.md section 9); another currency is named after the number. */
export function money(n: number, currency: string): string {
  const small = n > 0 && n < 0.005;
  const text = small ? "0.01" : n.toFixed(2);
  const under = small ? "<" : "";
  return currency === "USD" || currency === "" ? `${under}$${text}` : `${under}${text} ${currency}`;
}

export interface Bar {
  day: string;
  by: Record<Source, number>;
  total: number;
  /** Requests of the day whose cost is an estimate, and whose cost is unknown. */
  estimated: number;
  unpriced: number;
}

/** The bars: for each day of the range, the requests, tokens or cost by source. A cost of more than one currency is not drawn: ask `spentOf` first. */
export function perDay(rows: ReportRow[], days: string[], metric: Metric): Bar[] {
  const out = new Map(days.map((d) => [d, { day: d, by: zero(), total: 0, estimated: 0, unpriced: 0 }]));
  for (const r of rows) {
    const bar = out.get(r.day);
    if (!bar) continue;
    const n = metric === "requests" ? r.requests : metric === "tokens" ? r.inputTokens + r.outputTokens : (amountOf(r) ?? 0);
    bar.by[r.source] += n;
    bar.total += n;
    bar.estimated += r.estimated ?? 0;
    bar.unpriced += r.unpriced ?? 0;
  }
  return [...out.values()];
}

/** The columns of the export, in this order (usage.md section 13.2). */
export const COLUMNS = ["provider", "model", "requests", "inputTokens", "outputTokens", "costUsd", ...SOURCES] as const;

type Cell = string | number | null;

/** The row of the table as the export has it: only numbers and names. */
export const cells = (t: TableRow): Record<(typeof COLUMNS)[number], Cell> => ({
  provider: t.provider,
  model: t.model,
  requests: t.requests,
  inputTokens: t.inputTokens,
  outputTokens: t.outputTokens,
  costUsd: t.costUsd === null ? null : Math.round(t.costUsd * 1_000_000) / 1_000_000,
  ...t.by,
});

/** A CSV field: quoted when it has a comma, a quote or a line end (RFC 4180); a text that a spreadsheet would run as a formula gets a quote in front. */
export function csvField(v: Cell): string {
  if (v === null) return "";
  const text = typeof v === "string" && /^[=+\-@]/.test(v) ? `'${v}` : String(v);
  return /[",\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

export function toCsv(table: TableRow[]): string {
  const lines = [COLUMNS.join(","), ...table.map((t) => COLUMNS.map((c) => csvField(cells(t)[c])).join(","))];
  return `${lines.join("\n")}\n`;
}

export function toJson(range: Range, table: TableRow[]): string {
  return `${JSON.stringify({ from: range.from, to: range.to, rows: table.map(cells) }, null, 2)}\n`;
}

/** Hand the text to the browser as a download. The daemon is not asked. */
export function download(name: string, text: string, mime: string) {
  const url = URL.createObjectURL(new Blob([text], { type: `${mime};charset=utf-8` }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
