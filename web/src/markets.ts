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
