// The read-only cards of the Network view (network-guard.md section 14). Every string is a text node: a host name, a DNS name or a router
// comment is never markdown, HTML or a link here. Three router states are told apart everywhere: not set up, unreachable, reachable.
import type { ReactNode } from "react";
import type { Alert } from "../../api";
import { showView } from "../../store";
import { ago, bits, bytes, left } from "./format";
import { isThreat, THREAT_WINDOW, type Block, type Device, type Entry, type Lists, type Overview, type Rate, type Top } from "./api";
import type { NetState } from "./routerApi";

/** What the owner's router is now. `null`: not read yet. */
export type RouterState = "unset" | "down" | "up" | null;

export function routerState(net: NetState | null, o: Overview | null): RouterState {
  if (!net) return null;
  if (!net.configured) return "unset";
  if (o) return o.router.ok ? "up" : "down";
  return net.router.ok ? "up" : "down";
}

function Card({ id, title, hint, children }: { id: string; title: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <section className="card net-card" data-card={id}>
      <h3>{title}</h3>
      {hint && <p className="hint">{hint}</p>}
      {children}
    </section>
  );
}

function Need({ state, what }: { state: RouterState; what: string }) {
  if (state === "unset") return <p className="net-state warn" data-state="not-set-up">The router is not set up, so {what} cannot be read. Set it up in Settings, Network.</p>;
  if (state === "down") return <p className="net-state warn" data-state="unreachable">The router does not answer, so {what} cannot be read now.</p>;
  return <p className="hint">Reading...</p>;
}

function Stat({ label, children, tone }: { label: string; children: ReactNode; tone?: "ok" | "warn" | "bad" }) {
  return (
    <div className={`net-stat${tone ? ` ${tone}` : ""}`}>
      <span className="net-stat-label">{label}</span>
      <b>{children}</b>
    </div>
  );
}

export function Status({ state, net, o, error }: { state: RouterState; net: NetState | null; o: Overview | null; error: string }) {
  const res = net?.router.resource;
  return (
    <Card id="status" title="Status">
      {state === "unset" && (
        <div className="net-state warn" data-state="not-set-up" role="status">
          <b>The router is not set up.</b> KAgent has no router to read, so nothing about your network is known. This is not "all clear".
          <div className="row">
            <button className="primary" onClick={() => showView("settings", "network")}>Set up the router</button>
          </div>
        </div>
      )}
      {state === "down" && (
        <div className="net-state bad" data-state="unreachable" role="status">
          <b>The router does not answer.</b> Nothing below is current: devices are the last ones seen, and no connections or rates can be read.
          <div className="net-why">{net?.router.error || error || "no answer"}</div>
          <div className="row">
            <button onClick={() => showView("settings", "network")}>Router settings</button>
          </div>
        </div>
      )}
      {state === null && <p className="hint">Reading...</p>}
      {state === "up" && (
        <div className="net-stats" data-state="reachable">
          <Stat label="Router" tone="ok">reachable{res ? ` (${String(res["board-name"] ?? "")} RouterOS ${String(res.version ?? "")})` : ""}</Stat>
          {o && (
            <>
              <Stat label="Blocking" tone={o.blocking.enabled ? undefined : "warn"}>{o.blocking.enabled ? "allowed" : "off (the kill switch is off)"}</Stat>
              <Stat label="Containment rules" tone={o.containmentReady === true ? "ok" : o.containmentReady === false ? "warn" : undefined}>
                {o.containmentReady === null ? "not read" : o.containmentReady ? "ready" : "missing on the router"}
              </Stat>
              <Stat label="Blocks in use">{o.blocking.used.entries} of {o.blocking.caps.entries}</Stat>
              <Stat label="Last minute / hour">{o.blocking.used.lastMinute} of {o.blocking.caps.perMinute} / {o.blocking.used.lastHour} of {o.blocking.caps.perHour}</Stat>
              <Stat label="Pause">{o.pauseUntil ? `until ${new Date(o.pauseUntil * 1000).toLocaleTimeString()}` : "none"}</Stat>
              <Stat label="Devices known">{o.counts.devices}</Stat>
              <Stat label="Open guard alerts" tone={o.counts.openHighGuardAlerts > 0 ? "bad" : undefined}>{o.counts.openGuardAlerts}{o.counts.openHighGuardAlerts > 0 ? ` (${o.counts.openHighGuardAlerts} high)` : ""}</Stat>
            </>
          )}
        </div>
      )}
    </Card>
  );
}

export function Threats({ alerts, state }: { alerts: Alert[] | null; state: RouterState }) {
  const rows = (alerts ?? []).filter((a) => isThreat(a));
  return (
    <Card id="threats" title="Threats" hint={`Alerts of the network rules in the last ${THREAT_WINDOW}. This view only shows them; nothing here blocks anything.`}>
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so no network rule runs: an empty list here would mean nothing.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer, so new threats cannot be seen now. The ones below were raised earlier.</p>}
      {alerts === null ? (
        <p className="hint">Reading...</p>
      ) : rows.length === 0 ? (
        state === "up" ? <p className="hint" data-state="none">No threats in the last {THREAT_WINDOW}.</p> : null
      ) : (
        <ul className="net-list">
          {rows.slice(0, 50).map((a) => (
            <li key={a.id} data-severity={a.severity}>
              <span className={`net-sev ${a.severity}`}>{a.severity}</span>
              <span className="net-title">{a.title}</span>
              <span className="hint">{a.status}{a.count > 1 ? `, seen ${a.count} times` : ""}, {ago(a.lastSeen || a.ts)}</span>
              {a.evidence[0] && <span className="net-evidence">{a.evidence[0].text}</span>}
            </li>
          ))}
          {rows.length > 50 && <li className="hint">and {rows.length - 50} more: see Alerts.</li>}
        </ul>
      )}
    </Card>
  );
}

export function Devices({ devices, state }: { devices: Device[] | null; state: RouterState }) {
  const rows = [...(devices ?? [])].sort((a, b) => b.lastSeen - a.lastSeen);
  return (
    <Card id="devices" title={`Devices${rows.length ? ` (${rows.length})` : ""}`}>
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so devices cannot be seen. Nothing is known about the network yet.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer. These are the devices last seen, not the ones on the network now.</p>}
      {devices === null ? (
        <p className="hint">Reading...</p>
      ) : rows.length === 0 ? (
        state === "up" ? <p className="hint" data-state="none">No device seen yet.</p> : null
      ) : (
        <div className="net-grid" role="table" aria-label="Devices">
          <div className="net-grid-row head" role="row">
            <span>Name</span><span>IP</span><span className="net-sm">MAC</span><span className="net-sm">First seen</span><span>Last seen</span>
          </div>
          {rows.slice(0, 300).map((d) => (
            <div className="net-grid-row" role="row" key={d.mac + d.ip}>
              <span title={d.hostname}>{d.hostname || <i className="hint">unknown</i>}</span>
              <span>{d.ip}</span>
              <span className="net-sm">{d.mac}</span>
              <span className="net-sm">{new Date(d.firstSeen * 1000).toLocaleDateString()}</span>
              <span>{ago(d.lastSeen)}</span>
            </div>
          ))}
        </div>
      )}
    </Card>
  );
}

export function Interfaces({ rates, state, error }: { rates: Rate[] | null; state: RouterState; error: string }) {
  return (
    <Card id="interfaces" title="Interfaces" hint="Rates of the router's interfaces, from two reads of its counters.">
      {state !== "up" ? <Need state={state} what="the interfaces" /> : error ? <p className="net-state bad" role="alert">{error}</p> : rates === null ? <p className="hint">Reading...</p> : rates.length === 0 ? <p className="hint" data-state="none">The router lists no interface.</p> : (
        <div className="net-grid ifaces" role="table" aria-label="Interfaces">
          <div className="net-grid-row head" role="row"><span>Name</span><span className="net-sm">Type</span><span>Down</span><span>Up</span><span className="net-sm">Total in / out</span></div>
          {rates.map((r) => (
            <div className="net-grid-row" role="row" key={r.name}>
              <span title={r.name}>{r.name}{r.running ? "" : " (down)"}</span>
              <span className="net-sm">{r.type}</span>
              <span>{bits(r.rxBps)}</span>
              <span>{bits(r.txBps)}</span>
              <span className="net-sm">{bytes(r.rxBytes)} / {bytes(r.txBytes)}</span>
            </div>
          ))}
        </div>
      )}
    </Card>
  );
}

export function Blocks({ blocks, state }: { blocks: Block[] | null; state: RouterState }) {
  return (
    <Card id="blocks" title={`Blocks${blocks && blocks.length ? ` (${blocks.length})` : ""}`} hint="Active blocks KAgent made. Read only here.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so nothing is blocked by KAgent.</p>}
      {blocks === null ? <p className="hint">Reading...</p> : blocks.length === 0 ? (state === "up" ? <p className="hint" data-state="none">No active block.</p> : null) : (
        <div className="net-grid blocks" role="table" aria-label="Blocks">
          <div className="net-grid-row head" role="row"><span>Target</span><span>Reason</span><span className="net-sm">By</span><span>Ends in</span></div>
          {blocks.map((b) => (
            <div className="net-grid-row" role="row" key={b.id}>
              <span title={b.target}>{b.target}</span>
              <span title={b.reason}>{b.reason}</span>
              <span className="net-sm">{b.by}</span>
              <span>{left(b.secondsLeft)}</span>
            </div>
          ))}
        </div>
      )}
    </Card>
  );
}

function One({ title, rows }: { title: string; rows: Entry[] | undefined }) {
  return (
    <div className="net-one" data-list={title}>
      <h4>{title} ({rows?.length ?? 0})</h4>
      {!rows || rows.length === 0 ? <p className="hint">empty</p> : (
        <ul className="net-list tight">
          {rows.map((e, i) => (
            <li key={i}><span title={e.value}>{e.value}</span>{e.note && <span className="hint">{e.note}</span>}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function ListsCard({ lists, state }: { lists: Lists | null; state: RouterState }) {
  return (
    <Card id="lists" title="Lists" hint="The addresses KAgent trusts, never blocks and never quarantines. Read only here.">
      {state === "unset" ? <p className="net-state warn" data-state="not-set-up">The router is not set up: KAgent has no lists to apply yet.</p> : lists === null ? <p className="hint">Reading...</p> : (
        <div className="net-lists">
          <One title="Trusted" rows={lists.trusted} />
          <One title="Never block" rows={lists.neverBlock} />
          <One title="Never quarantine" rows={lists.neverQuarantine} />
        </div>
      )}
    </Card>
  );
}

export function TopCard({ top }: { top: Top[] | null }) {
  if (!top || top.length === 0) return null;
  return (
    <Card id="top" title="Top traffic (last hour)">
      <div className="net-grid top" role="table" aria-label="Top traffic">
        {top.map((t, i) => (
          <div className="net-grid-row" role="row" key={i}>
            <span title={t.device}>{t.device}</span>
            <span title={`${t.remote}:${t.port}`}>{t.remote}:{t.port}</span>
            <span className="num">{bytes(t.bytes)}</span>
          </div>
        ))}
      </div>
    </Card>
  );
}
