// The read-only cards of the Network view (network-guard.md section 14). Every string is a text node: a host name, a DNS name or a router
// comment is never markdown, HTML or a link here. Three router states are told apart everywhere: not set up, unreachable, reachable.
import type { ReactNode } from "react";
import { showView } from "../../store";
import { bits, bytes } from "./format";
import type { Overview, Rate, Top } from "./api";
import type { NetState } from "./routerApi";

/** What the owner's router is now. `null`: not read yet. */
export type RouterState = "unset" | "down" | "up" | null;

export function routerState(net: NetState | null, o: Overview | null): RouterState {
  if (!net) return null;
  if (!net.configured) return "unset";
  if (o) return o.router.ok ? "up" : "down";
  return net.router.ok ? "up" : "down";
}

export function Card({ id, title, hint, children }: { id: string; title: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <section className="card net-card" data-card={id}>
      <h3>{title}</h3>
      {hint && <p className="hint">{hint}</p>}
      {children}
    </section>
  );
}

export function Need({ state, what }: { state: RouterState; what: string }) {
  if (state === "unset") return <p className="net-state warn" data-state="not-set-up">The router is not set up, so {what} cannot be read. Set it up in Settings, Network.</p>;
  if (state === "down") return <p className="net-state warn" data-state="unreachable">The router does not answer, so {what} cannot be read now.</p>;
  return <p className="hint">Reading...</p>;
}

export function Stat({ label, children, tone }: { label: string; children: ReactNode; tone?: "ok" | "warn" | "bad" }) {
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
