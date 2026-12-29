// The feeds of Settings -> Markets (markets.md section 4): the starter list with switches and its terms, the owner's own with Test, and the
// stock price key (markets.md section 5).
import { useState } from "react";
import { api } from "../../api";
import { fmtTime, type MarketFeed } from "../../markets";
import CardState from "../form/CardState";
import Select from "../Select";
import { GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import type { useMarketState } from "./useMarketState";

interface Own {
  id: string;
  name: string;
  url: string;
  kind: string;
}

type Load = ReturnType<typeof useMarketState>;

const slug = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 30) || "feed";

function State({ f }: { f: MarketFeed }) {
  if (f.error) return <span className="hint ui-inline-bad">failing: {f.error}</span>;
  if (!f.lastOk) return <span className="hint">not read yet</span>;
  return (
    <span className="hint">
      read {fmtTime(f.lastOk)}, {f.items} items
    </span>
  );
}

export function Feeds({ load, disabled, custom }: { load: Load; disabled: string[]; custom: Own[] }) {
  const state = load.data;
  const { save } = useSettingPatch();
  const [draft, setDraft] = useState<Own>({ id: "", name: "", url: "", kind: "news" });
  const [test, setTest] = useState<{ ok: boolean; text: string } | null>(null);
  const runTest = async () => {
    setTest({ ok: true, text: "Testing..." });
    const r = await api.post<{ ok: boolean; title?: string; items?: number; newest?: string; error?: string }>("/api/markets/feeds/test", { url: draft.url });
    setTest(r.ok ? { ok: true, text: `A feed: "${r.title || draft.url}", ${r.items} items. Newest: ${r.newest || "none"}` } : { ok: false, text: r.error ?? "not a feed" });
  };
  return (
    <GroupCard title="News feeds" description="Published feeds, read at most once every 5 minutes each, through the same guard as the web tools. Only the headline, link, a short summary and the date are kept.">
      <CardState load={load}>{null}</CardState>
      <ul className="mkset-list" data-testid="feeds">
        {(state?.feeds ?? []).filter((f) => !f.custom).map((f) => (
          <li key={f.id} className="mkset-item" data-feed={f.id}>
            <Toggle title={`Read ${f.name}`} checked={!disabled.includes(f.id)} onChange={(on) => void save("markets", { feeds: { disabled: on ? disabled.filter((d) => d !== f.id) : [...disabled, f.id] } })} />
            <span className="grow">
              <b>{f.name}</b> <span className="hint">{f.kind.replace("_", " ")}</span>
              <br />
              <span className="hint">{f.note}</span> <State f={f} />
            </span>
          </li>
        ))}
        {custom.map((f) => (
          <li key={f.id} className="mkset-item" data-feed={f.id}>
            <span className="grow">
              <b>{f.name}</b> <span className="hint">{f.url}</span>
            </span>
            <button onClick={() => void save("markets", { feeds: { custom: custom.filter((c) => c.id !== f.id) } })}>Remove</button>
          </li>
        ))}
      </ul>
      <Row label="Add a feed" hint="An RSS or Atom address you are allowed to read. Test makes one request and shows what it found." stacked>
        <div className="mkset-item">
          <input aria-label="Feed name" placeholder="Name" value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          <input aria-label="Feed address" placeholder="https://example.org/feed.xml" value={draft.url} onChange={(e) => setDraft({ ...draft, url: e.target.value })} />
          <Select aria-label="Feed kind" value={draft.kind} onChange={(e) => setDraft({ ...draft, kind: e.target.value })}>
            {["news", "central_bank", "regulator", "crypto"].map((k) => (
              <option key={k} value={k}>
                {k.replace("_", " ")}
              </option>
            ))}
          </Select>
          <button disabled={!draft.url.trim()} onClick={() => void runTest()}>
            Test
          </button>
          <button
            className="primary"
            disabled={!draft.url.trim() || !draft.name.trim()}
            onClick={() =>
              void save("markets", { feeds: { custom: [...custom, { ...draft, id: `${slug(draft.name)}-${custom.length + 1}` }] } }).then((s) => {
                if (s) {
                  setDraft({ id: "", name: "", url: "", kind: draft.kind });
                  setTest(null);
                }
              })
            }
          >
            Add feed
          </button>
        </div>
        {test && (
          <div className={`mkset-test${test.ok ? "" : " bad"}`} data-testid="feed-test" role="status">
            {test.text}
          </div>
        )}
      </Row>
    </GroupCard>
  );
}

export function Prices({ load }: { load: Load }) {
  const { data: state, reload } = load;
  const [key, setKey] = useState("");
  const [error, setError] = useState("");
  const av = state?.sources.find((s) => s.class === "stock");
  const kr = state?.sources.find((s) => s.class === "crypto");
  const setKeyNow = () =>
    api.put("/api/markets/stocks-key", { key }).then(
      () => {
        setKey("");
        setError("");
        reload();
      },
      (e) => setError(e instanceof Error ? e.message : String(e)),
    );
  return (
    <GroupCard title="Prices" description="Public market data, read within each source's limits. Quotes that are late say so.">
      <CardState load={load}>{null}</CardState>
      <Row label="Crypto: Kraken" hint="Public market data, no key. At most 20 requests a minute; one poll of all your coins a minute.">
        <span data-testid="source-crypto">{kr ? (kr.error ? `failing: ${kr.error}` : "ready") : "..."}</span>
      </Row>
      <Row label="Stocks: Alpha Vantage" hint="Needs your free key (25 requests a day). Its quotes are those of the close: shown as delayed. Never a key that can trade.">
        <div className="mkset-item">
          <span data-testid="source-stock">{av ? (av.ready ? `key set, ${av.usedToday} of ${av.budget.perDay ?? "-"} requests used today` : "disabled: no key yet") : "..."}</span>
          <input type="password" aria-label="Stock data key" placeholder="data key" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} />
          <button className="primary" disabled={key.trim().length < 16} onClick={() => void setKeyNow()}>
            Save key
          </button>
          <button disabled={!state?.stocksKey.configured} onClick={() => void api.del("/api/markets/stocks-key").then(reload)}>
            Remove key
          </button>
        </div>
        {error && <p className="ui-inline-bad">{error}</p>}
      </Row>
    </GroupCard>
  );
}
