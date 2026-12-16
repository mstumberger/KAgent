// Holdings the owner types in (markets.md section 14), as the window reads them. Every amount is text the daemon made; nothing here computes money.
import { api } from "./api";

export interface HoldLot {
  id: number;
  quantity: string;
  price: string;
  date: string;
  note: string;
}

export interface Position {
  ticker: string;
  name: string;
  class: string | null;
  currency: string;
  onWatchlist: boolean;
  quantity: string;
  avgPrice: string;
  cost: string;
  stop: string | null;
  lots: HoldLot[];
  price: string | null;
  ageSecs: number | null;
  current: boolean;
  delayed: boolean;
  note: string;
  value: string | null;
  gain: string | null;
  gainPct: number | null;
  dayChange: string | null;
  dayChangePct: number | null;
  stopDistancePct: number | null;
}

export interface Totals {
  currency: string;
  positions: number;
  counted: number;
  notCounted: number;
  cost: string;
  value: string;
  gain: string;
  gainPct: number | null;
  dayChange: string;
}

/** The totals of every currency in one (markets.md section 14.11); `converted` is null while the owner has not turned it on. */
export interface Converted {
  enabled: boolean;
  currency: string;
  total: (Omit<Totals, "currency"> & { currency: string; rateDate: string | null; rates: { currency: string; perEur: string }[] }) | null;
  /** Why there is no total (no rate yet, a rate that is too old, a currency the ECB does not publish). */
  unknown: string | null;
}

export interface HoldingsData {
  positions: Position[];
  totals: Totals[];
  converted?: Converted | null;
  limits: { lots: number; perAsset: number; note: number };
}

export interface LotFields {
  ticker: string;
  quantity: string;
  price: string;
  date: string;
  note: string;
}

const AMOUNT = /^(\d{1,12}(\.\d{0,8})?|\.\d{1,8})$/;

/** The sentence the daemon would give for a lot that cannot be right, or "" when it may be sent. Mirrors `holdings.rs`; the daemon is the judge. */
export function checkLot(f: LotFields, tickers: string[], today = new Date().toISOString().slice(0, 10)): string {
  if (!tickers.includes(f.ticker)) return f.ticker ? `${f.ticker} is not on the watchlist: add it in Settings -> Markets first` : "pick an asset from the watchlist";
  for (const [field, text] of [["quantity", f.quantity], ["price", f.price]] as const) {
    const t = text.trim();
    if (!AMOUNT.test(t) || !(Number(t) > 0)) return `${field} is a number above 0 with at most 8 decimals`;
    if (Number(t) > 1e9) return `${field} is at most 1000000000`;
  }
  const d = f.date.trim();
  if (d && (!/^\d{4}-\d{2}-\d{2}$/.test(d) || Number.isNaN(Date.parse(d)) || d > today)) return "date is a day like 2026-11-30, not in the future";
  if ([...f.note.trim()].length > 120 || /[\u0000-\u001f\u007f]/.test(f.note)) return "the note is at most 120 characters without control characters";
  return "";
}

export const checkStop = (text: string): string => (AMOUNT.test(text.trim()) && Number(text) > 0 && Number(text) <= 1e9 ? "" : "stop is a number above 0 with at most 8 decimals");

export const getHoldings = () => api.get<HoldingsData>("/api/markets/holdings");
export const addLot = (f: LotFields) => api.post<Position>("/api/markets/holdings", f);
export const updateLot = (id: number, f: LotFields) => api.put<Position>(`/api/markets/holdings/lots/${id}`, f);
export const deleteLot = (id: number) => api.del<void>(`/api/markets/holdings/lots/${id}`);
export const setStop = (ticker: string, stop: string | null) => api.put<Position>(`/api/markets/holdings/${ticker}/stop`, { stop });
export const deletePosition = (ticker: string) => api.del<void>(`/api/markets/holdings/${ticker}`);

/** `3 days`, `12 minutes`: the age of a quote. */
export function fmtAge(secs: number): string {
  if (secs >= 86_400) return `${Math.floor(secs / 86_400)} day${secs >= 2 * 86_400 ? "s" : ""}`;
  if (secs >= 3600) return `${Math.floor(secs / 3600)} hours`;
  return `${Math.max(0, Math.floor(secs / 60))} minutes`;
}

const HIDE_KEY = "kagent.markets.hideAmounts";
/** Whether the amounts are hidden; a convenience of this browser, the page works without storage. */
export function readHidden(): boolean {
  try {
    return localStorage.getItem(HIDE_KEY) === "1";
  } catch {
    return false;
  }
}
export function writeHidden(on: boolean): void {
  try {
    localStorage.setItem(HIDE_KEY, on ? "1" : "0");
  } catch {
    /* no storage: the toggle still works for this page */
  }
}
