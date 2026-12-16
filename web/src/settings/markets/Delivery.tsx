// Thresholds, channels per urgency, quiet hours and the model switches of Settings -> Markets (markets.md sections 2, 5, 6 and 8).
import { useStore } from "../../store";
import { GroupCard, Row, Toggle } from "../ui";
import { useDraft } from "../useDraft";
import { useSettingPatch } from "../useSettingPatch";

type Channels = { telegram: boolean; desktop: boolean };
const TIME = /^([01]?\d|2[0-3]):[0-5]\d$/;
const QUIET = /^([01]?\d|2[0-3]):[0-5]\d-([01]?\d|2[0-3]):[0-5]\d$/;

export function Thresholds() {
  const cfg = useStore().state?.settings?.markets?.thresholds ?? {};
  const { save } = useSettingPatch();
  const crypto = cfg.crypto ?? { pct: 7, hours: 1 };
  const stock = cfg.stock ?? { pct: 4, hours: 24 };
  const [d, setD, dirty] = useDraft({ crypto, stock });
  const set = (cls: "crypto" | "stock", key: "pct" | "hours", v: number) => setD({ ...d, [cls]: { ...d[cls], [key]: v } });
  const ok = (["crypto", "stock"] as const).every((c) => d[c].pct >= 0.5 && d[c].pct <= 50 && d[c].hours >= 1 && d[c].hours <= 168);
  return (
    <GroupCard title="Price thresholds" description="A move beyond these on a watched asset is an event of its own, with the numbers. It is a fact about the past, not a forecast.">
      {(["crypto", "stock"] as const).map((c) => (
        <Row key={c} label={c === "crypto" ? "Crypto" : "Stocks"} hint={c === "crypto" ? "Default 7 % in 1 hour." : "Default 4 % in 1 day (24 hours)."}>
          <div className="mkset-item">
            <input type="number" className="mkset-num" aria-label={`${c} percent`} step="0.5" min="0.5" max="50" value={d[c].pct} onChange={(e) => set(c, "pct", Number(e.target.value))} /> %
            <input type="number" className="mkset-num" aria-label={`${c} hours`} min="1" max="168" value={d[c].hours} onChange={(e) => set(c, "hours", Number(e.target.value))} /> hours
          </div>
        </Row>
      ))}
      <div className="row">
        <button className="primary" disabled={!dirty || !ok} onClick={() => void save("markets", { thresholds: d })}>
          Save thresholds
        </button>
      </div>
    </GroupCard>
  );
}

export function Delivery() {
  const cfg = useStore().state?.settings?.markets ?? {};
  const { save } = useSettingPatch();
  const ch = cfg.channels ?? {};
  const defaults: Record<string, Channels> = { now: { telegram: true, desktop: true }, soon: { telegram: true, desktop: false }, digest: { telegram: true, desktop: false } };
  const [quiet, setQuiet, quietDirty] = useDraft(cfg.quietHours ?? "23:00-07:00");
  const [evening, setEvening, eveningDirty] = useDraft(cfg.eveningAt ?? "18:00");
  const [max, setMax, maxDirty] = useDraft(cfg.maxNowPerHour ?? 3);
  const valid = QUIET.test(quiet.trim()) && TIME.test(evening.trim()) && max >= 1 && max <= 20;
  const put = (urg: "now" | "soon" | "digest", patch: Partial<Channels>) => void save("markets", { channels: { [urg]: { ...(ch[urg] ?? defaults[urg]), ...patch } } });
  return (
    <GroupCard title="How you are told" description="Every alert carries its evidence and ends with what it is based on and Not advice. Quiet hours hold every alert, now included: nothing wakes you.">
      {(["now", "soon", "digest"] as const).map((u) => (
        <Row key={u} label={u === "now" ? "Now" : u === "soon" ? "Soon (a digest every 2 hours in the day)" : "Digest (morning and evening summaries)"}>
          <div className="mkset-item">
            <Toggle label="Telegram" checked={(ch[u] ?? defaults[u]).telegram} onChange={(telegram) => put(u, { telegram })} />
            <Toggle label="Desktop" checked={(ch[u] ?? defaults[u]).desktop} onChange={(desktop) => put(u, { desktop })} />
          </div>
        </Row>
      ))}
      <Row label="Speak now alerts" hint="Through a live voice session, else the speech provider. Off until you say so.">
        <Toggle title="Speak market alerts" checked={cfg.spokenAlerts ?? false} onChange={(spokenAlerts) => void save("markets", { spokenAlerts })} />
      </Row>
      <Row label="Quiet hours" hint="HH:MM-HH:MM. Held alerts go into the morning summary.">
        <input aria-label="Market quiet hours" value={quiet} onChange={(e) => setQuiet(e.target.value)} />
      </Row>
      <Row label="Evening summary at" hint="HH:MM.">
        <input aria-label="Evening summary time" value={evening} onChange={(e) => setEvening(e.target.value)} />
      </Row>
      <Row label="At most this many now alerts an hour" hint="The rest are folded into one message.">
        <input type="number" className="mkset-num" aria-label="Alerts an hour" min={1} max={20} value={max} onChange={(e) => setMax(Number(e.target.value))} />
      </Row>
      <div className="row">
        <button className="primary" disabled={!(quietDirty || eveningDirty || maxDirty) || !valid} onClick={() => void save("markets", { quietHours: quiet.trim(), eveningAt: evening.trim().padStart(5, "0"), maxNowPerHour: max })}>
          Save delivery settings
        </button>
      </div>
    </GroupCard>
  );
}

const CURRENCY = /^[A-Z]{3}$/;

/** Holdings totals in one currency (markets.md section 14.11): off until switched on; the rates are the ECB's, fetched once a day. */
export function Currency() {
  const cfg = useStore().state?.settings?.markets?.fx ?? {};
  const { save } = useSettingPatch();
  const [cur, setCur, dirty] = useDraft(cfg.currency ?? "EUR");
  const valid = CURRENCY.test(cur.trim().toUpperCase());
  return (
    <GroupCard title="Holdings in one currency" description="Adds a total of your holdings in one currency, with the euro reference rates of the European Central Bank (for information only), fetched once a working day from ecb.europa.eu. The date of the rate is shown. With no rate, or one over 5 days old, the total says unknown.">
      <Row label="Show a total in one currency" hint="Off until you turn it on. Nothing is fetched while it is off.">
        <Toggle title="Show a total in one currency" checked={cfg.enabled ?? false} onChange={(enabled) => void save("markets", { fx: { enabled } })} />
      </Row>
      <Row label="Currency" hint="Three capital letters: EUR, USD, GBP, CHF ... one the ECB publishes.">
        <input aria-label="Total currency" className="mkset-num" maxLength={3} value={cur} onChange={(e) => setCur(e.target.value.toUpperCase())} />
      </Row>
      <div className="row">
        <button className="primary" disabled={!dirty || !valid} onClick={() => void save("markets", { fx: { currency: cur.trim().toUpperCase() } })}>
          Save currency
        </button>
      </div>
    </GroupCard>
  );
}

export function Classifier() {
  const cfg = useStore().state?.settings?.markets ?? {};
  const { save } = useSettingPatch();
  return (
    <GroupCard title="Reading headlines" description="A model labels a headline (type, direction, scope); the table above, not the model, decides how urgent it is.">
      <Row label="Use a local model" hint="An installed Ollama model reads headlines on this machine. The prompt holds the headline only: no watchlist, no amounts.">
        <Toggle title="Use a local model" checked={cfg.localModel ?? true} onChange={(localModel) => void save("markets", { localModel })} />
      </Row>
      <Row label="Allow a cloud model for headlines" hint="Only when no local model is installed, and only the headline is sent: never your watchlist as a whole, never amounts.">
        <Toggle title="Allow a cloud model for headlines" checked={cfg.cloudHeadlines ?? false} onChange={(cloudHeadlines) => void save("markets", { cloudHeadlines })} />
      </Row>
    </GroupCard>
  );
}
