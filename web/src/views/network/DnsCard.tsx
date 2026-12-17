// The DNS card (network-guard.md section 23.9): which names one device asked for, from the short sessions of the router's sniffer the owner
// starts here. Watch opens the confirm sheet with the cost (FastTrack off while it runs) and what it cannot see (DNS over HTTPS); a session
// ends by itself. The names are read again every 3 s only while a session runs and the page is shown. Every name is a text node.
import { useCallback, useEffect, useState } from "react";
import { ApiError } from "../../api";
import Select from "../../settings/Select";
import { hours, type Act } from "./actions";
import type { Device } from "./api";
import { Card, type RouterState } from "./Cards";
import { clockLeft, guard, type DnsRows, type DnsSession } from "./guardApi";

const say = (e: unknown) => (e instanceof ApiError ? e.message : String(e));
// A session lasts at most 10 minutes (netguard.dns.sessionMinutes is 1 to 10).
const CHOICES = [1, 2, 5, 10];
const time = (ts: number) => new Date(ts * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });

export default function DnsCard({ session, devices, state, onAct, reload }: { session: DnsSession | null; devices: Device[]; state: RouterState; onAct: (a: Act) => void; reload: () => void }) {
  const running = !!session?.running;
  const [device, setDevice] = useState("");
  const [minutes, setMinutes] = useState(10);
  const [rows, setRows] = useState<DnsRows | null>(null);
  const [msg, setMsg] = useState("");
  const [busy, setBusy] = useState(false);
  const picked = running ? session!.device : device || devices[0]?.ip || "";
  const max = session?.sessionMinutes ?? 10;
  const choices = CHOICES.filter((m) => m <= max);
  const name = (ip: string) => {
    const d = devices.find((x) => x.ip === ip);
    return d ? d.name || d.hostname : "";
  };

  const load = useCallback(async () => {
    if (!picked) return;
    try {
      setRows(await guard.dns(picked));
    } catch (e) {
      setMsg(say(e));
    }
  }, [picked]);

  useEffect(() => {
    if (state === "unset" || !session?.enabled) return;
    void load();
    if (!running) return;
    const until = session?.until ?? 0;
    const t = window.setInterval(() => {
      if (document.hidden) return;
      // Past its time the daemon has ended it: read the session again, not only the names.
      if (until && Date.now() / 1000 > until + 1) reload();
      void load();
    }, 3000);
    return () => {
      window.clearInterval(t);
    };
  }, [load, running, state, session?.enabled, session?.until, reload]);

  const stop = async () => {
    setBusy(true);
    setMsg("");
    try {
      await guard.stopDns();
      reload();
    } catch (e) {
      setMsg(say(e));
    } finally {
      setBusy(false);
    }
  };
  const left = session?.until ? session.until - Date.now() / 1000 : (session?.secondsLeft ?? 0);
  return (
    <Card id="dns" title="DNS of a device" hint="Which names one device of your network asks for. While a session runs the router turns FastTrack off, so a session is short and ends by itself. DNS over HTTPS (secure DNS in browsers, many phones) cannot be seen.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so no DNS session can run.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer, so a DNS session cannot start now. Names seen earlier are below.</p>}
      {state !== "unset" && session && !session.enabled && (
        <div className="net-state warn" data-state="dns-off">
          <b>DNS sessions are off.</b> Only you can switch them on, and only you start a session. KAgent never starts one by itself.
          <div className="row">
            <button data-act="dns-switch" onClick={() => onAct({ kind: "dnsSwitch", enabled: true })}>Allow DNS sessions...</button>
          </div>
        </div>
      )}
      {state !== "unset" && session?.enabled && (
        <>
          {running ? (
            <div className="net-state ok" data-state="dns-running" role="status">
              <b>Watching {name(session.device) ? `${name(session.device)} (${session.device})` : session.device}</b>: {clockLeft(left)} left, then it ends by itself. {session.received} packets from the router{session.foreign ? `, ${session.foreign} from other addresses dropped` : ""}{session.dropped ? `, ${session.dropped} questions over the limit dropped` : ""}.
              <div className="row">
                <button className="primary" data-act="dns-stop" disabled={busy} onClick={() => void stop()}>{busy ? "Stopping..." : "Stop"}</button>
              </div>
            </div>
          ) : (
            <div className="row net-row">
              <Select value={picked} onChange={(e) => { setDevice(e.target.value); setRows(null); }} aria-label="DNS device" disabled={devices.length === 0}>
                {devices.map((d) => (
                  <option key={d.mac + d.ip} value={d.ip}>{d.name || d.hostname ? `${d.name || d.hostname} (${d.ip})` : d.ip}</option>
                ))}
              </Select>
              <Select value={minutes} onChange={(e) => setMinutes(Number(e.target.value))} aria-label="DNS minutes">
                {choices.map((m) => (
                  <option key={m} value={m}>{hours(m)}</option>
                ))}
              </Select>
              <button className="primary" data-act="dns-watch" disabled={!picked || state !== "up"} onClick={() => onAct({ kind: "dnsWatch", device: picked, name: name(picked), minutes: Math.min(minutes, max) })}>Watch DNS...</button>
              <button data-act="dns-switch" onClick={() => onAct({ kind: "dnsSwitch", enabled: false })}>Switch off...</button>
            </div>
          )}
          {!running && session.stuck ? (
            <div className="net-state bad" role="alert" data-state="dns-stuck">
              <b>The router's sniffer may still be running</b>, or your own sniffer settings were not written back yet. KAgent tries again at each check.
              {session.lastError ? ` The router said: ${session.lastError}` : ""}
              <div className="row">
                <button className="primary" data-act="dns-stop" disabled={busy} onClick={() => void stop()}>{busy ? "Stopping..." : "Stop again"}</button>
              </div>
            </div>
          ) : (
            session.lastError && <p className="net-state bad" role="alert" data-state="dns-error">The last stop did not reach the router: {session.lastError}</p>
          )}
          {rows === null ? (
            picked ? <p className="hint">Reading...</p> : <p className="hint" data-state="none">No device seen yet.</p>
          ) : rows.rows.length === 0 ? (
            <p className="hint" data-state="none">No DNS question of {rows.device} in the last 24 hours. Only the sessions you start are seen.</p>
          ) : (
            <div className="net-grid dns" role="table" aria-label="DNS questions">
              <div className="net-grid-row head" role="row"><span>Time</span><span>Name</span><span>Type</span></div>
              {rows.rows.slice(0, 300).map((r, i) => (
                <div className="net-grid-row" role="row" key={`${r.ts}-${i}`}>
                  <span>{time(r.ts)}</span>
                  <span title={r.name}>{r.name}</span>
                  <span>{r.type}</span>
                </div>
              ))}
              {rows.total > 300 && <p className="hint">and {rows.total - 300} more, the newest are shown.</p>}
            </div>
          )}
        </>
      )}
      {msg && <p className="net-state bad" role="alert" data-state="failed">{msg}</p>}
    </Card>
  );
}
