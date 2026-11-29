// The event stream of the Markets view (markets.md section 10): filters, and each event's evidence.
import { useEffect, useState } from "react";
import { getEvents, fmtTime, type EventFilter, type MarketEvent } from "../../markets";
import Select from "../../settings/Select";

const URGENCIES = ["now", "soon", "digest", "drop"];

function Evidence({ e }: { e: MarketEvent }) {
  return (
    <div className="mk-evidence" data-testid="evidence">
      <p className="mk-why">
        <b>Why {e.urgency}:</b> {e.why}
      </p>
      {e.numbers.length > 0 && (
        <ul className="mk-numbers">
          {e.numbers.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      )}
      <div className="hint">
        {e.sourceCount} source{e.sourceCount === 1 ? "" : "s"}
      </div>
      <ul className="mk-sources">
        {e.sources.map((s) => (
          <li key={`${s.feed}|${s.link}|${s.title}`}>
            <span className="hint">{fmtTime(s.ts)}</span> <b>{s.feedName}</b>:{" "}
            {s.link ? (
              <a href={s.link} target="_blank" rel="noreferrer noopener">
                {s.title}
              </a>
            ) : (
              <span>{s.title}</span>
            )}
          </li>
        ))}
      </ul>
      {(e.types.length > 0 || e.tags.length > 0) && (
        <div className="hint">
          Found in the words: {[...e.types, ...e.tags.filter((t) => !e.types.includes(t))].join(", ")}
        </div>
      )}
      <div className="hint">Not advice. Facts, their sources and the rule that decided.</div>
    </div>
  );
}

export default function Events({ types, assets, tick }: { types: string[]; assets: string[]; tick: number }) {
  const [filter, setFilter] = useState<EventFilter>({ urgency: "", asset: "", type: "" });
  const [events, setEvents] = useState<MarketEvent[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    void getEvents(filter).then((list) => {
      if (live) setEvents(list);
    });
    return () => {
      live = false;
    };
  }, [filter, tick]);
  const set = (patch: Partial<EventFilter>) => setFilter({ ...filter, ...patch });
  return (
    <section className="card mk-events">
      <div className="mk-bar">
        <h3>Events</h3>
        <label className="inline">
          Urgency
          <Select aria-label="Filter by urgency" value={filter.urgency} onChange={(e) => set({ urgency: e.target.value })}>
            <option value="">all</option>
            {URGENCIES.map((u) => (
              <option key={u} value={u}>
                {u}
              </option>
            ))}
          </Select>
        </label>
        <label className="inline">
          Asset
          <Select aria-label="Filter by asset" value={filter.asset} onChange={(e) => set({ asset: e.target.value })}>
            <option value="">all</option>
            {assets.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </Select>
        </label>
        <label className="inline">
          Type
          <Select aria-label="Filter by type" value={filter.type} onChange={(e) => set({ type: e.target.value })}>
            <option value="">all</option>
            <option value="price">price</option>
            {types.map((t) => (
              <option key={t} value={t}>
                {t}
              </option>
            ))}
          </Select>
        </label>
      </div>
      {events && events.length === 0 && <div className="empty">No events{filter.urgency || filter.asset || filter.type ? " for this filter" : " yet"}.</div>}
      {(events ?? []).map((e) => (
        <article key={e.id} className="mk-event" data-id={e.id} data-urgency={e.urgency}>
          <button className="mk-event-head" aria-expanded={open === e.id} onClick={() => setOpen(open === e.id ? null : e.id)}>
            <span className={`mk-urg mk-urg-${e.urgency}`}>{e.urgency}</span>
            <span className="mk-title">{e.title}</span>
            {e.assets.map((a) => (
              <span key={a} className="mk-asset">
                {a}
              </span>
            ))}
            <span className="hint mk-count">
              {e.sourceCount} source{e.sourceCount === 1 ? "" : "s"}
            </span>
            <span className="hint">{fmtTime(e.lastTs)}</span>
          </button>
          {open === e.id && <Evidence e={e} />}
        </article>
      ))}
    </section>
  );
}
