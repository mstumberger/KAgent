// The watchlist of Settings -> Markets (markets.md section 3): add, remove, rename. Saved at once to `<config>/markets.json`.
import { useEffect, useState } from "react";
import { api } from "../../api";
import { getWatchlist, type MarketAsset } from "../../markets";
import Select from "../Select";
import { GroupCard } from "../ui";

type Asset = Pick<MarketAsset, "ticker" | "name" | "aliases" | "class">;

export default function Watchlist({ on }: { on: boolean }) {
  const [assets, setAssets] = useState<Asset[]>([]);
  const [error, setError] = useState("");
  const [add, setAdd] = useState<Asset>({ ticker: "", name: "", aliases: [], class: "crypto" });
  useEffect(() => {
    void getWatchlist().then((l) => setAssets(l.map(({ ticker, name, aliases, class: c }) => ({ ticker, name, aliases, class: c }))));
  }, []);
  const put = (next: Asset[]) =>
    api.put<{ assets: MarketAsset[] }>("/api/markets/watchlist", { assets: next }).then(
      (r) => {
        setError("");
        setAssets(r.assets.map(({ ticker, name, aliases, class: c }) => ({ ticker, name, aliases, class: c })));
        return true;
      },
      (e) => {
        setError(e instanceof Error ? e.message : String(e));
        return false;
      },
    );
  const adding = add.ticker.trim() !== "";
  return (
    <GroupCard title="Watchlist" description="The assets you follow. News is matched to them by ticker, name and alias; prices are read for them.">
      <ul className="mkset-list" data-testid="watchlist">
        {assets.map((a) => (
          <li key={a.ticker} className="mkset-item" data-ticker={a.ticker}>
            <b>{a.ticker}</b>
            <span className="grow">
              {a.name || "(no name)"} <span className="hint">{a.class}</span>
            </span>
            <input
              aria-label={`Aliases of ${a.ticker}`}
              defaultValue={a.aliases.join(", ")}
              placeholder="aliases, comma separated"
              onBlur={(e) => {
                const aliases = e.target.value.split(",").map((s) => s.trim()).filter(Boolean);
                if (aliases.join("|") !== a.aliases.join("|")) void put(assets.map((x) => (x.ticker === a.ticker ? { ...x, aliases } : x)));
              }}
            />
            <button aria-label={`Remove ${a.ticker}`} onClick={() => void put(assets.filter((x) => x.ticker !== a.ticker))}>
              Remove
            </button>
          </li>
        ))}
        {assets.length === 0 && <li className="hint">Nothing on the list yet.</li>}
      </ul>
      <div className="mkset-item">
        <input aria-label="New ticker" placeholder="Ticker, e.g. BTC" value={add.ticker} onChange={(e) => setAdd({ ...add, ticker: e.target.value })} />
        <input aria-label="New name" placeholder="Name, e.g. Bitcoin" value={add.name} onChange={(e) => setAdd({ ...add, name: e.target.value })} />
        <Select aria-label="New class" value={add.class} onChange={(e) => setAdd({ ...add, class: e.target.value as Asset["class"] })}>
          <option value="crypto">crypto</option>
          <option value="stock">stock</option>
        </Select>
        <button
          className="primary"
          disabled={!adding}
          onClick={() =>
            void put([...assets, add]).then((ok) => {
              if (ok) setAdd({ ticker: "", name: "", aliases: [], class: add.class });
            })
          }
        >
          Add to the watchlist
        </button>
      </div>
      {error && <p className="ui-inline-bad">{error}</p>}
      {!on && <p className="hint">Market watch is off: the list is kept, nothing is read for it.</p>}
    </GroupCard>
  );
}
