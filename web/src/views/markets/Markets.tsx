// The Markets view, a tab of Alerts (markets.md section 10): the watchlist with price, change and a sparkline, and the events with their evidence.
import { useEffect, useState } from "react";
import { fmtPct, fmtPrice, getState, getWatchlist, type MarketAsset, type MarketState } from "../../markets";
import { showView } from "../../store";
import Events from "./Events";
import Holdings from "./Holdings";
import Rules from "./Rules";
import Spark from "./Spark";
import "./markets.css";

const REFRESH_MS = 30_000;

function Row({ a }: { a: MarketAsset }) {
  const tone = a.changePct == null ? "" : a.changePct < 0 ? "down" : "up";
  return (
    <tr className="mk-row" data-ticker={a.ticker}>
      <th scope="row">
        <b>{a.ticker}</b> <span className="hint">{a.name}</span>
      </th>
      <td className="mk-price">{a.price == null ? <span className="hint">no quote yet</span> : fmtPrice(a.price)}</td>
      <td className={`mk-change ${tone}`}>{a.changePct == null ? "" : fmtPct(a.changePct)}</td>
      <td>
        <Spark values={a.spark} label={a.ticker} />
      </td>
      <td className="mk-flags">
        {a.delayed && (
          <span className="mk-flag" title={a.note}>
            delayed
          </span>
        )}
        {a.stale && <span className="mk-flag stale">stale</span>}
        <span className="hint">{a.source}</span>
      </td>
    </tr>
  );
}

export default function Markets() {
  const [state, setState] = useState<MarketState | null>(null);
  const [assets, setAssets] = useState<MarketAsset[]>([]);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let live = true;
    const load = () => {
      void getState().then((s) => {
        if (!live) return;
        setState(s);
        if (s.enabled) void getWatchlist().then((l) => live && setAssets(l));
        setTick((t) => t + 1);
      });
    };
    load();
    const t = setInterval(load, REFRESH_MS);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, []);
  if (!state) return <div className="mk">loading...</div>;
  if (!state.enabled) {
    return (
      <div className="mk" data-testid="markets-off">
        <div className="empty">
          Market watch is off. It reads news feeds and public prices for your own watchlist, tells you what moved and why, and never trades or predicts. Nothing is fetched until you
          switch it on in{" "}
          <button className="link-btn inline" onClick={() => showView("settings", "markets")}>
            Settings -&gt; Markets
          </button>
          .
        </div>
      </div>
    );
  }
  return (
    <div className="mk" data-testid="markets">
      <section className="card mk-watch">
        <h3>Watchlist</h3>
        {assets.length === 0 ? (
          <div className="empty">The watchlist is empty. Add assets in Settings -&gt; Markets.</div>
        ) : (
          <table className="mk-table">
            <tbody>
              {assets.map((a) => (
                <Row key={a.ticker} a={a} />
              ))}
            </tbody>
          </table>
        )}
        <div className="hint">Prices come from public sources and may be late: a delayed quote says so. Not advice.</div>
      </section>
      <Holdings tickers={assets.map((a) => a.ticker)} tick={tick} />
      <Rules tickers={assets.map((a) => a.ticker)} tick={tick} />
      <Events types={state.types} assets={assets.map((a) => a.ticker)} tick={tick} />
    </div>
  );
}
