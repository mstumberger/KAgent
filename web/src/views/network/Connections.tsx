// The live connections of a device (network-guard.md section 14). One read of the router's table per press of "Read connections", never on
// its own; "Refresh every 10 s" is the owner's tick, off by default, and stops with the view and with an idle page. The rows are drawn by a
// fixed-row window: up to 5000 rows, about 60 nodes.
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "../../api";
import Select from "../../settings/Select";
import { bytes } from "./format";
import { read, type Conns, type Device } from "./api";
import type { RouterState } from "./Cards";
import type { Act } from "./actions";

export const ROW_H = 30;
const VIEW_H = 360;
const OVERSCAN = 10;

type Phase = { kind: "idle" } | { kind: "busy" } | { kind: "error"; text: string } | { kind: "done"; data: Conns; at: number };

/** The first and one past the last row to draw for a scroll position. */
export function windowOf(scrollTop: number, viewH: number, count: number): [number, number] {
  const first = Math.max(0, Math.floor(scrollTop / ROW_H) - OVERSCAN);
  const last = Math.min(count, Math.ceil((scrollTop + viewH) / ROW_H) + OVERSCAN);
  return [first, Math.max(first, last)];
}

/** An IPv4 address that is not of the home network or reserved: the only kind that is blocked (the daemon checks again). */
export function isPublic(ip: string): boolean {
  const m = /^(\d+)\.(\d+)\.(\d+)\.(\d+)$/.exec(ip);
  if (!m) return false;
  const [a, b] = [Number(m[1]), Number(m[2])];
  return !(a === 0 || a === 10 || a === 127 || a >= 224 || (a === 100 && b >= 64 && b <= 127) || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168));
}

function Table({ data, devices, onAct }: { data: Conns; devices: Device[]; onAct: (a: Act) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState<[number, number]>(() => windowOf(0, VIEW_H, data.rows.length));
  const frame = useRef(0);
  const update = useCallback(() => {
    frame.current = 0;
    const el = box.current;
    if (el) setRange(windowOf(el.scrollTop, el.clientHeight || VIEW_H, data.rows.length));
  }, [data.rows.length]);
  useEffect(() => {
    update();
    return () => {
      if (frame.current) cancelAnimationFrame(frame.current);
    };
  }, [update]);
  const [first, last] = range;
  return (
    <div className="cn-table" role="table" aria-label="Live connections" aria-rowcount={data.rows.length + 1}>
      <div className="cn-row cn-head" role="row">
        <span role="columnheader">From</span>
        <span role="columnheader">To</span>
        <span role="columnheader" className="cn-sm">Name</span>
        <span role="columnheader" className="cn-sm">Proto</span>
        <span role="columnheader">State</span>
        <span role="columnheader">Bytes</span>
        <span role="columnheader" className="cn-sm">Program</span>
        <span role="columnheader">Actions</span>
      </div>
      <div
        className="cn-scroll"
        ref={box}
        style={{ height: Math.min(VIEW_H, Math.max(ROW_H, data.rows.length * ROW_H)) }}
        onScroll={() => {
          if (!frame.current) frame.current = requestAnimationFrame(update);
        }}
        tabIndex={0}
        aria-label="Connection rows"
      >
        <div style={{ height: first * ROW_H }} aria-hidden="true" />
        {data.rows.slice(first, last).map((c, i) => (
          <div className="cn-row" role="row" aria-rowindex={first + i + 2} key={first + i}>
            <span role="cell" title={`${c.src}:${c.sport}`}>{c.src}:{c.sport}</span>
            <span role="cell" title={`${c.dst}:${c.dport}`}>{c.dst}:{c.dport}</span>
            <span role="cell" className="cn-sm" title={c.name}>{c.name}</span>
            <span role="cell" className="cn-sm">{c.proto}</span>
            <span role="cell">{c.state}</span>
            <span role="cell">{bytes(c.origBytes + c.replBytes)}</span>
            <span role="cell" className="cn-sm" title={c.process ? `pid ${c.process.pid}` : undefined}>{c.process ? c.process.name : ""}</span>
            <span role="cell" className="net-actions">
              {isPublic(c.dst) && <button data-act="block-1h" title={`Block ${c.dst} for 1 hour`} onClick={() => onAct({ kind: "block", target: c.dst, minutes: 60, who: c.name || undefined })}>Block 1 h</button>}
              {!data.thisPc && devices.some((d) => d.ip === c.src) && <button data-act="quarantine-1h" title={`Quarantine ${c.src} for 1 hour`} onClick={() => { const d = devices.find((x) => x.ip === c.src); onAct({ kind: "quarantine", device: c.src, name: d ? d.name || d.hostname : "", minutes: 60 }); }}>Quarantine</button>}
            </span>
          </div>
        ))}
        <div style={{ height: Math.max(0, data.rows.length - last) * ROW_H }} aria-hidden="true" />
      </div>
    </div>
  );
}

export default function Connections({ devices, state, onAct }: { devices: Device[]; state: RouterState; onAct: (a: Act) => void }) {
  const [device, setDevice] = useState("");
  const [auto, setAuto] = useState(false);
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const alive = useRef(true);
  const busy = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const go = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setPhase((p) => (p.kind === "done" ? p : { kind: "busy" }));
    try {
      const data = await read.connections(device);
      if (alive.current) setPhase({ kind: "done", data, at: Date.now() });
    } catch (e) {
      if (alive.current) setPhase({ kind: "error", text: e instanceof ApiError ? e.message : String(e) });
    } finally {
      busy.current = false;
    }
  }, [device]);

  // The owner's tick: every 10 s, only while the page is shown. The interval is window.setInterval, which the idle page stops.
  useEffect(() => {
    if (!auto) return;
    const t = window.setInterval(() => {
      if (!document.hidden) void go();
    }, 10_000);
    return () => window.clearInterval(t);
  }, [auto, go]);

  const down = state !== "up";
  return (
    <section className="card net-card" data-card="connections">
      <h3>Live connections</h3>
      <p className="hint">One read of the router's connection table, only when you press the button. Programs are named for this PC only.</p>
      <div className="net-bar">
        <div className="net-pick">
          <span>Device</span>
          <Select value={device} onChange={(e) => { setDevice(e.target.value); setPhase({ kind: "idle" }); }} aria-label="Device">
            <option value="">All devices</option>
            {devices.map((d) => (
              <option key={d.mac + d.ip} value={d.ip}>{d.hostname ? `${d.hostname} (${d.ip})` : d.ip}</option>
            ))}
          </Select>
        </div>
        <button className="primary" disabled={down || phase.kind === "busy"} onClick={() => void go()}>
          {phase.kind === "busy" ? "Reading..." : "Read connections"}
        </button>
        <label className="inline net-auto">
          <input type="checkbox" checked={auto} disabled={down} onChange={(e) => setAuto(e.target.checked)} /> Refresh every 10 s
        </label>
      </div>
      {down && <p className="net-state warn" data-state={state === "unset" ? "not-set-up" : state === "down" ? "unreachable" : "loading"}>{state === "unset" ? "The router is not set up, so no connection can be read. Set it up in Settings, Network." : state === "down" ? "The router does not answer, so no connection can be read now." : "Reading the router's state..."}</p>}
      {phase.kind === "error" && <p className="net-state bad" role="alert" data-state="error">{phase.text}</p>}
      {phase.kind === "done" && (
        <>
          {phase.data.cut && (
            <p className="net-state warn" data-state="cut">
              The router's table was cut: showing {phase.data.rows.length.toLocaleString()} of {phase.data.total.toLocaleString()} connections. Pick one device to see the rest of its connections.
            </p>
          )}
          {phase.data.unreadable > 0 && <p className="net-state warn">{phase.data.unreadable} entries of the table could not be read.</p>}
          {phase.data.rows.length === 0 ? <p className="hint" data-state="none">No connection matches{device ? " this device" : ""}.</p> : <Table data={phase.data} devices={devices} onAct={onAct} />}
          <p className="hint net-foot">
            {phase.data.rows.length.toLocaleString()} rows read {new Date(phase.at).toLocaleTimeString()}.
            {phase.data.processNote ? ` ${phase.data.processNote}.` : ""}
          </p>
        </>
      )}
    </section>
  );
}
