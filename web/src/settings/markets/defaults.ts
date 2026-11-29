import type { MarketRule } from "../../api";

/** What the daemon uses while the owner has not saved a table (`markets/urgency.rs`): the page shows the same. */
export const DEFAULT_RULES: MarketRule[] = [
  { id: "noise", urgency: "drop", types: ["opinion", "prediction", "sponsored"], minSources: 0, touches: false, price: false, newOnly: false, maxAgeMin: null, note: "an opinion piece, a price prediction or sponsored content" },
  { id: "severe", urgency: "now", types: ["exchange_failure", "hack", "emergency_rate", "trading_halt", "bankruptcy"], minSources: 2, touches: true, price: false, newOnly: false, maxAgeMin: 180, note: "a severe type of event, reported by two or more sources, on your watchlist or the whole market" },
  { id: "price-threshold", urgency: "now", types: [], minSources: 0, touches: true, price: true, newOnly: false, maxAgeMin: 60, note: "a price moved beyond your threshold on a watched asset" },
  { id: "severe-single", urgency: "soon", types: ["exchange_failure", "hack", "emergency_rate", "trading_halt", "bankruptcy"], minSources: 0, touches: true, price: false, newOnly: false, maxAgeMin: null, note: "a severe type with one source so far; it waits for a second" },
  { id: "relevant", urgency: "soon", types: [], minSources: 0, touches: true, price: false, newOnly: true, maxAgeMin: null, note: "new and relevant to your watchlist, not severe" },
  { id: "other", urgency: "digest", types: [], minSources: 0, touches: false, price: false, newOnly: false, maxAgeMin: null, note: "everything else goes to the summaries" },
];

