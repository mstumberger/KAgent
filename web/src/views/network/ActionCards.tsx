// The Threats and Devices cards with the owner's buttons (network-guard.md section 21). A button opens the confirm sheet (the page owns it);
// Ignore and naming a device change nothing on the router. Every string shown is a text node.
import { useState } from "react";
import { ApiError, type Alert } from "../../api";
import { ack, send, type Act } from "./actions";
import { Card, type RouterState } from "./Cards";
import { ago } from "./format";
import { isThreat, THREAT_WINDOW, type Device } from "./api";

const say = (e: unknown) => (e instanceof ApiError ? e.message : String(e));

/** Alerts the buttons make no sense for: they name no address. */
const NO_TARGET = ["guard-containment-missing", "router-unreachable"];

function AlertButtons({ a, onAct, reload }: { a: Alert; onAct: (act: Act) => void; reload: () => void }) {
  const [msg, setMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const ask = async (kind: "block1h" | "block1d" | "quarantine" | "trust") => {
    setMsg("");
    setBusy(true);
    try {
      const t = await send.targets(a.id);
      const who = t.deviceName || undefined;
      if (kind === "quarantine") {
        if (!t.device) return setMsg("This alert names no device of your network to quarantine.");
        return onAct({ kind: "quarantine", device: t.device, name: t.deviceName ?? "", minutes: 60, alertId: a.id });
      }
      if (kind === "trust") {
        const v = t.remote ?? t.device;
        if (!v) return setMsg("This alert names no address to trust.");
        return onAct({ kind: "trust", value: v, alertId: a.id, who });
      }
      if (!t.remote) return setMsg("This alert names no internet address to block. A device of your network is quarantined, not blocked.");
      onAct({ kind: "block", target: t.remote, minutes: kind === "block1h" ? 60 : 1440, alertId: a.id, who });
    } catch (e) {
      setMsg(say(e));
    } finally {
      setBusy(false);
    }
  };
  const ignore = async () => {
    setBusy(true);
    try {
      await ack(a.id, "ignored from the Network view");
      reload();
    } catch (e) {
      setMsg(say(e));
    } finally {
      setBusy(false);
    }
  };
  const noTarget = NO_TARGET.includes(a.rule);
  return (
    <span className="net-actions" data-actions={a.id}>
      {!noTarget && (
        <>
          <button disabled={busy} data-act="block-1h" onClick={() => void ask("block1h")}>Block 1 hour</button>
          <button disabled={busy} data-act="block-1d" onClick={() => void ask("block1d")}>Block 1 day</button>
          <button disabled={busy} data-act="quarantine-1h" onClick={() => void ask("quarantine")}>Quarantine 1 hour</button>
          <button disabled={busy} data-act="trust" onClick={() => void ask("trust")}>Trust</button>
        </>
      )}
      <button disabled={busy} data-act="ignore" onClick={() => void ignore()}>Ignore</button>
      {msg && <span className="net-state warn net-note" role="status" data-state="no-target">{msg}</span>}
    </span>
  );
}

export function Threats({ alerts, state, onAct, reload }: { alerts: Alert[] | null; state: RouterState; onAct: (a: Act) => void; reload: () => void }) {
  const rows = (alerts ?? []).filter((a) => isThreat(a));
  return (
    <Card id="threats" title="Threats" hint={`Alerts of the network rules in the last ${THREAT_WINDOW}. KAgent never acts by itself: every button here asks you first.`}>
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so no network rule runs: an empty list here would mean nothing.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer, so new threats cannot be seen now, and the buttons cannot reach it. The alerts below were raised earlier.</p>}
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
              {a.status === "open" && state !== "unset" && <AlertButtons a={a} onAct={onAct} reload={reload} />}
            </li>
          ))}
          {rows.length > 50 && <li className="hint">and {rows.length - 50} more: see Alerts.</li>}
        </ul>
      )}
    </Card>
  );
}

function DeviceRow({ d, onAct, reload, setError }: { d: Device; onAct: (a: Act) => void; reload: () => void; setError: (m: string) => void }) {
  const [edit, setEdit] = useState<string | null>(null);
  const shown = d.name || d.hostname;
  const save = async () => {
    try {
      await send.name(d.mac, edit ?? "");
      setEdit(null);
      reload();
    } catch (e) {
      setError(say(e));
    }
  };
  return (
    <div className="net-grid-row" role="row" data-device={d.ip}>
      <span title={d.hostname}>
        {edit !== null ? (
          <input value={edit} maxLength={40} aria-label={`Name for ${d.ip}`} autoFocus onChange={(e) => setEdit(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void save(); if (e.key === "Escape") setEdit(null); }} />
        ) : (
          <>
            {shown || <i className="hint">unknown</i>}
            {d.quarantined && <b className="net-badge" data-state="quarantined"> quarantined</b>}
          </>
        )}
      </span>
      <span>{d.ip}</span>
      <span className="net-sm">{d.mac}</span>
      <span className="net-sm">{new Date(d.firstSeen * 1000).toLocaleDateString()}</span>
      <span>{ago(d.lastSeen)}</span>
      <span className="net-actions">
        {edit !== null ? (
          <button data-act="name-save" onClick={() => void save()}>Save</button>
        ) : (
          <button data-act="name" onClick={() => setEdit(d.name ?? "")}>Name</button>
        )}
        {!d.quarantined && <button data-act="quarantine-1h" onClick={() => onAct({ kind: "quarantine", device: d.ip, name: shown, minutes: 60 })}>Quarantine 1 hour</button>}
      </span>
    </div>
  );
}

export function Devices({ devices, state, onAct, reload }: { devices: Device[] | null; state: RouterState; onAct: (a: Act) => void; reload: () => void }) {
  const rows = [...(devices ?? [])].sort((a, b) => b.lastSeen - a.lastSeen);
  const [error, setError] = useState("");
  return (
    <Card id="devices" title={`Devices${rows.length ? ` (${rows.length})` : ""}`} hint="Name a device so the alerts say who it is. Quarantine cuts it off from everything but the router.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so devices cannot be seen. Nothing is known about the network yet.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer. These are the devices last seen, not the ones on the network now.</p>}
      {error && <p className="net-state bad" role="alert">{error}</p>}
      {devices === null ? (
        <p className="hint">Reading...</p>
      ) : rows.length === 0 ? (
        state === "up" ? <p className="hint" data-state="none">No device seen yet.</p> : null
      ) : (
        <div className="net-grid devices" role="table" aria-label="Devices">
          <div className="net-grid-row head" role="row">
            <span>Name</span><span>IP</span><span className="net-sm">MAC</span><span className="net-sm">First seen</span><span>Last seen</span><span>Actions</span>
          </div>
          {rows.slice(0, 300).map((d) => (
            <DeviceRow key={d.mac + d.ip} d={d} onAct={onAct} reload={reload} setError={setError} />
          ))}
        </div>
      )}
    </Card>
  );
}
