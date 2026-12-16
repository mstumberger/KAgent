// The capture card (network-guard.md section 24.6): what THIS PC sends and receives for a few seconds, the DNS names it asks for or its
// connections, captured by KAgent's root helper (KAgent itself never captures). Capture opens a sheet that says what runs and what is kept;
// the one confirm sends one request and the answer is shown here once, nothing is saved. It does not need the router. Every name and address
// is a text node.
import { useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import Dialog from "../../settings/dialog";
import Select from "../../settings/Select";
import { Card } from "./Cards";
import { bytes } from "./format";

export interface CaptureInfo {
  interfaces: { name: string; default: boolean }[];
  helper: { status: string; supports: boolean | null; note: string };
  maxSeconds: number;
  commands: string[];
}

interface DnsRecord {
  name: string;
  type: string;
  server: string;
  count: number;
}

interface ConnRecord {
  proto: string;
  local: string;
  localPort: number;
  remote: string;
  remotePort: number;
  bytesOut: number;
  bytesIn: number;
  packetsOut: number;
  packetsIn: number;
}

export interface CaptureAnswer {
  kind: "dns" | "conns";
  iface: string;
  seconds: number;
  frames: number;
  skipped: number;
  dropped: number;
  unreadable: number;
  /** Whether this PC forwards packets for others; then what it forwards is in the list too. null: not known. */
  forwards: boolean | null;
  records: (DnsRecord | ConnRecord)[];
}

type Kind = "dns" | "conns";
const SECONDS = [5, 10, 30];
const SHOWN = 500;
const say = (e: unknown) => (e instanceof ApiError ? e.message : String(e));
const end = (ip: string, port: number) => (port ? (ip.includes(":") ? `[${ip}]:${port}` : `${ip}:${port}`) : ip);
const WHAT: Record<Kind, string> = { dns: "DNS names this PC asks for", conns: "this PC's connections" };
const FORWARDS = (f: boolean | null) =>
  f === true
    ? "This PC forwards packets for others (Docker, virtual machines, a hotspot): what it forwards is in the list too."
    : f === false
      ? "This PC forwards nothing for others."
      : "Whether this PC forwards packets for others is not known: what it forwards would be in the list too.";

function Sheet({ kind, iface, seconds, busy, onCancel, onConfirm }: { kind: Kind; iface: string; seconds: number; busy: boolean; onCancel: () => void; onConfirm: () => void }) {
  const lines = [
    { label: "What", text: `The ${WHAT[kind]}, on ${iface}: this PC's own traffic and what it forwards (Docker, virtual machines, a hotspot).` },
    { label: "How long", text: `${seconds} seconds, then it ends by itself.` },
    { label: "How", text: "KAgent's root helper opens the capture as root and drops root at once. KAgent itself never captures. Your helper may ask for your password." },
    { label: "What is kept", text: kind === "dns" ? "Only the names asked for, their type, the DNS server and how often. Never an answer or any other content." : "Only addresses, ports, and bytes and packets each way. Never the content of a packet." },
    { label: "Saved", text: "Nothing. The answer is shown here once and is gone when you leave the page." },
    { label: "Not seen", text: "Other devices of your network (the DNS card shows those), and DNS over HTTPS (secure DNS in browsers)." },
  ];
  return (
    <Dialog
      title={`Capture on this PC for ${seconds} seconds?`}
      onClose={() => {
        if (!busy) onCancel();
      }}
      footer={
        <>
          <button onClick={onCancel} disabled={busy}>Cancel</button>
          <button className="primary" data-act="confirm" disabled={busy} onClick={onConfirm}>{busy ? `Capturing for ${seconds} s...` : `Capture ${seconds} s`}</button>
        </>
      }
    >
      <div className="net-sheet" data-sheet="capture">
        <dl>
          {lines.map((l) => (
            <div key={l.label}>
              <dt>{l.label}</dt>
              <dd>{l.text}</dd>
            </div>
          ))}
        </dl>
      </div>
    </Dialog>
  );
}

function Answer({ a }: { a: CaptureAnswer }) {
  const rows = a.records.slice(0, SHOWN);
  return (
    <div data-state="capture-result" role="status">
      <p className="hint">
        {a.records.length} {a.kind === "dns" ? "names" : "connections"} from {a.frames} frames on {a.iface} in {a.seconds} s.
        {a.skipped ? ` ${a.skipped} frames of other hosts were not read.` : ""}
        {a.dropped ? ` ${a.dropped} over the limit of 5000 were left out.` : ""}
        {a.unreadable ? ` ${a.unreadable} could not be read.` : ""}
      </p>
      <p className={a.forwards === false ? "hint" : "net-state warn"} data-state="forwards" data-forwards={String(a.forwards)}>{FORWARDS(a.forwards)}</p>
      {a.records.length === 0 ? (
        <p className="hint" data-state="none">Nothing was seen in that time.</p>
      ) : a.kind === "dns" ? (
        <div className="net-grid capture-dns" role="table" aria-label="Captured DNS names">
          <div className="net-grid-row head" role="row"><span>Name</span><span>Type</span><span className="net-sm">Server</span><span>Count</span></div>
          {(rows as DnsRecord[]).map((r, i) => (
            <div className="net-grid-row" role="row" key={`${r.name}-${r.type}-${r.server}-${i}`}>
              <span className="net-wrap">{r.name}</span>
              <span>{r.type}</span>
              <span className="net-sm" title={r.server}>{r.server}</span>
              <span>{r.count}</span>
            </div>
          ))}
        </div>
      ) : (
        <div className="net-grid capture-conns" role="table" aria-label="Captured connections">
          <div className="net-grid-row head" role="row"><span>Proto</span><span className="net-sm">This PC</span><span className="net-wrap">Remote</span><span>Out</span><span>In</span></div>
          {(rows as ConnRecord[]).map((r, i) => (
            <div className="net-grid-row" role="row" key={`${r.proto}-${r.local}-${r.localPort}-${r.remote}-${r.remotePort}-${i}`}>
              <span>{r.proto}</span>
              <span className="net-sm" title={end(r.local, r.localPort)}>{end(r.local, r.localPort)}</span>
              <span className="net-wrap">{end(r.remote, r.remotePort)}</span>
              <span>{bytes(r.bytesOut)}<span className="net-sm"> / {r.packetsOut}</span></span>
              <span>{bytes(r.bytesIn)}<span className="net-sm"> / {r.packetsIn}</span></span>
            </div>
          ))}
        </div>
      )}
      {a.records.length > SHOWN && <p className="hint">and {a.records.length - SHOWN} more, the busiest are shown.</p>}
    </div>
  );
}

export default function CaptureCard() {
  const [info, setInfo] = useState<CaptureInfo | null>(null);
  const [error, setError] = useState("");
  const [iface, setIface] = useState("");
  const [kind, setKind] = useState<Kind>("dns");
  const [seconds, setSeconds] = useState(10);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<CaptureAnswer | null>(null);
  const [failed, setFailed] = useState("");

  useEffect(() => {
    let alive = true;
    api.get<CaptureInfo>("/api/netguard/capture").then(
      (i) => {
        if (alive) setInfo(i);
      },
      (e) => {
        if (alive) setError(say(e));
      },
    );
    return () => {
      alive = false;
    };
  }, []);

  const picked = iface || info?.interfaces[0]?.name || "";
  const missing = info !== null && info.helper.status !== "installed";
  const old = info?.helper.supports === false;
  const run = async () => {
    setBusy(true);
    setFailed("");
    try {
      setAnswer(await api.post<CaptureAnswer>("/api/netguard/capture", { iface: picked, seconds, kind }));
    } catch (e) {
      setFailed(say(e));
    } finally {
      setBusy(false);
      setAsking(false);
    }
  };
  return (
    <Card id="capture" title="Capture on this PC" hint="What this PC itself sends and receives, and what it forwards, for a few seconds: the DNS names it asks for, or its connections. Only names, addresses and counts, never content; nothing is saved.">
      {error && <p className="net-state bad" role="alert" data-state="failed">{error}</p>}
      {!info && !error && <p className="hint">Reading...</p>}
      {info && (missing || old) && (
        <div className="net-state warn" data-state={missing ? "helper-missing" : "helper-old"}>
          <b>{missing ? "KAgent's root helper is not installed or not safe to use" : "KAgent's root helper is older than this KAgent"}</b>, so no capture can run. You install it yourself in a terminal; KAgent never runs these:
          <pre className="net-pre">{info.commands.join("\n")}</pre>
        </div>
      )}
      {info && !missing && info.helper.supports === null && info.helper.note && <p className="hint" data-state="helper-unknown">Whether the helper can capture is not known yet: {info.helper.note}.</p>}
      {info && (
        <div className="row net-row">
          <Select value={picked} onChange={(e) => setIface(e.target.value)} aria-label="Capture interface" disabled={info.interfaces.length === 0}>
            {info.interfaces.map((i) => (
              <option key={i.name} value={i.name}>{i.default ? `${i.name} (default route)` : i.name}</option>
            ))}
          </Select>
          <Select value={kind} onChange={(e) => setKind(e.target.value as Kind)} aria-label="Capture kind">
            <option value="dns">DNS names</option>
            <option value="conns">Connections</option>
          </Select>
          <Select value={seconds} onChange={(e) => setSeconds(Number(e.target.value))} aria-label="Capture seconds">
            {SECONDS.filter((s) => s <= info.maxSeconds).map((s) => (
              <option key={s} value={s}>{s} seconds</option>
            ))}
          </Select>
          <button className="primary" data-act="capture" disabled={!picked || missing || old || busy} onClick={() => setAsking(true)}>{busy ? "Capturing..." : "Capture..."}</button>
        </div>
      )}
      {failed && <p className="net-state bad" role="alert" data-state="capture-failed">{failed}</p>}
      {answer && <Answer a={answer} />}
      {asking && <Sheet kind={kind} iface={picked} seconds={seconds} busy={busy} onCancel={() => setAsking(false)} onConfirm={() => void run()} />}
    </Card>
  );
}
