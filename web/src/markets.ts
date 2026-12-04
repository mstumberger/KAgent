// Market watch as the window reads it (docs/specs/markets.md section 9). Nothing here writes a number of its own: every price, change and
// reason is what the daemon sent.
import { api } from "./api";

export type Urgency = "now" | "soon" | "digest" | "drop";

export interface MarketAsset {
  ticker: string;
  name: string;
  aliases: string[];
  class: "crypto" | "stock";
  price: number | null;
  changePct: number | null;
  ts: number | null;
  source: string;
  delayed: boolean;
  stale: boolean;
  note: string;
  spark: number[];
}

export interface MarketSource {
  feed: string;
  feedName: string;
  link: string;
  title: string;
  ts: number;
}

export interface MarketEvent {
  id: string;
  title: string;
  firstTs: number;
  lastTs: number;
  sources: MarketSource[];
  sourceCount: number;
  assets: string[];
  tags: string[];
  types: string[];
  urgency: Urgency;
  rule: string;
  why: string;
  numbers: string[];
  kind: string;
  held: boolean;
  details: string;
}

export interface MarketFeed {
  id: string;
  name: string;
  url: string;
  kind: string;
  note: string;
  enabled: boolean;
  custom: boolean;
  lastFetch: number;
  lastOk: number;
  failures: number;
  error: string;
  items: number;
  title: string;
}

export interface MarketState {
  enabled: boolean;
  quiet: boolean;
  feeds: MarketFeed[];
  sources: { name: string; class: string; delayed: boolean; ready: boolean; failures: number; error: string; budget: { perMin: number; perDay: number | null }; usedToday: number }[];
  stocksKey: { configured: boolean };
  events24h: number;
  assets: number;
  types: string[];
  model: { local: boolean; cloudHeadlines: boolean; available: boolean };
}

export interface EventFilter {
  urgency: string;
  asset: string;
  type: string;
}

export const getState = () => api.get<MarketState>("/api/markets");
export const getWatchlist = () => api.get<{ assets: MarketAsset[] }>("/api/markets/watchlist").then((r) => r.assets);
export const getEvents = (f: EventFilter) => {
  const q = new URLSearchParams();
  if (f.urgency) q.set("urgency", f.urgency);
  if (f.asset) q.set("asset", f.asset);
  if (f.type) q.set("type", f.type);
  return api.get<{ events: MarketEvent[] }>(`/api/markets/events?${q.toString()}`).then((r) => r.events);
};

/** `59654.9` as `59,655`, `0.1234` as `0.1234`. */
export function fmtPrice(p: number): string {
  if (p >= 1000) return Math.round(p).toLocaleString("en-US");
  return p >= 1 ? p.toFixed(2) : p.toFixed(4);
}

export const fmtPct = (c: number) => `${c >= 0 ? "+" : "-"}${Math.abs(c).toFixed(1)} %`;

export const fmtTime = (ts: number) => new Date(ts * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });

// The owner's rules (markets.md section 13). The daemon is the judge of every rule; the ranges here only let the form say so before sending.
export type RuleCondition = "drawdown" | "fall" | "rise" | "price_below" | "price_above" | "below_average" | "above_average" | "volatility_ratio" | "volume_ratio";

export interface ConditionInfo {
  label: string;
  /** What the number is: percent, times, or a price. */
  unit: "%" | "x" | "price";
  value: [number, number];
  days: [number, number] | null;
}

export const CONDITIONS: Record<RuleCondition, ConditionInfo> = {
  drawdown: { label: "is below its highest close by", unit: "%", value: [0.5, 95], days: [2, 400] },
  fall: { label: "fell over the window by", unit: "%", value: [0.5, 95], days: [1, 400] },
  rise: { label: "rose over the window by", unit: "%", value: [0.5, 1000], days: [1, 400] },
  price_below: { label: "is at or under the price", unit: "price", value: [Number.MIN_VALUE, 1e12], days: null },
  price_above: { label: "is at or over the price", unit: "price", value: [Number.MIN_VALUE, 1e12], days: null },
  below_average: { label: "is under its average close by", unit: "%", value: [0, 95], days: [2, 400] },
  above_average: { label: "is over its average close by", unit: "%", value: [0, 1000], days: [2, 400] },
  volatility_ratio: { label: "daily changes vary more than before, by", unit: "x", value: [1.1, 20], days: [5, 200] },
  volume_ratio: { label: "last day's volume is above the average, by", unit: "x", value: [1.1, 100], days: [2, 200] },
};

export interface MarketRule {
  id: string;
  name: string;
  ticker: string;
  condition: RuleCondition;
  value: number;
  days: number;
  cooldownHours: number;
  enabled: boolean;
  words: string;
  text: string;
  state: { armed: boolean; lastFired: number | null; fired: number; lastEval: number; note: string };
  now: { text: string | null; why?: string; fired?: boolean };
}

export interface RuleFields {
  name: string;
  ticker: string;
  condition: RuleCondition;
  value: number;
  days: number;
  cooldownHours: number;
}

export interface BacktestHorizon {
  days: number;
  n: number;
  missing: number;
  higher: number;
  lower: number;
  equal: number;
  tooFew: boolean;
  dist: { min: number; p25: number; median: number; p75: number; max: number } | null;
}

export interface BacktestResult {
  ok: boolean;
  name: string;
  rule: string;
  words: string;
  ticker: string;
  firstDay: string;
  lastDay: string;
  candles: number;
  skipped: number;
  evaluated: number;
  fires: number;
  fireList: { day: string; close: number; reading: string }[];
  horizons: BacktestHorizon[];
  worstDrawdown20: number | null;
  notes: string[];
  series: { day: string; close: number }[];
  limits: string;
}

/** The sentence the daemon would give for a form that cannot be right, or "" when it may be sent. Mirrors `Rule::check`. */
export function checkRule(f: RuleFields, tickers: string[]): string {
  const c = CONDITIONS[f.condition];
  if (f.name.trim().length < 1 || f.name.trim().length > 60) return "give a name of 1 to 60 characters";
  if (!tickers.includes(f.ticker)) return f.ticker ? `${f.ticker} is not on the watchlist` : "pick an asset from the watchlist";
  if (!Number.isFinite(f.value) || f.value < c.value[0] || f.value > c.value[1]) {
    return c.unit === "price" ? `value for ${f.condition} is a price above 0` : `value for ${f.condition} is ${c.value[0]} to ${c.value[1]} (${c.unit === "%" ? "percent" : "times"})`;
  }
  if (c.days && (!Number.isInteger(f.days) || f.days < c.days[0] || f.days > c.days[1])) return `days for ${f.condition} is ${c.days[0]} to ${c.days[1]}`;
  if (!Number.isInteger(f.cooldownHours) || f.cooldownHours < 1 || f.cooldownHours > 720) return "cooldown is 1 to 720 hours";
  return "";
}

export const getRules = () => api.get<{ rules: MarketRule[] }>("/api/markets/rules").then((r) => r.rules);
export const createRule = (f: RuleFields) => api.post<MarketRule>("/api/markets/rules", f);
export const updateRule = (id: string, f: RuleFields) => api.put<MarketRule>(`/api/markets/rules/${id}`, f);
export const setRuleEnabled = (id: string, enabled: boolean) => api.put<MarketRule>(`/api/markets/rules/${id}/enabled`, { enabled });
export const deleteRule = (id: string) => api.del<void>(`/api/markets/rules/${id}`);
export const backtestRule = (body: { ruleId: string } | { rule: RuleFields }) => api.post<BacktestResult>("/api/markets/rules/backtest", body);

export const fmtDay = (ts: number) => new Date(ts * 1000).toLocaleDateString([], { month: "short", day: "numeric" });
