// The blocking switch, the Blocks card with undo, and the Lists card with its editing (network-guard.md section 21). The switch is the
// owner's: it asks with a sheet, and KAgent never pastes the setup lines on the router: this card only shows them.
import { useState } from "react";
import { ApiError } from "../../api";
import { send, LIST_NAMES, type Act, type ListKey } from "./actions";
import { Card, Stat, type RouterState } from "./Cards";
import { left } from "./format";
import { read, type Block, type Device, type Entry, type Lists, type Overview } from "./api";

const say = (e: unknown) => (e instanceof ApiError ? e.message : String(e));

function Setup() {
  const [lines, setLines] = useState<string[] | null>(null);
  const [err, setErr] = useState("");
  const [copied, setCopied] = useState(false);
  if (lines === null) {
    return (
      <div className="row">
        <button data-act="show-setup" onClick={() => void read.setup().then((s) => setLines(s.lines), (e) => setErr(say(e)))}>Show the lines to paste on the router</button>
        {err && <span className="net-state bad" role="alert">{err}</span>}
      </div>
    );
  }
  return (
    <div data-state="setup">
      <p className="hint">These are the lines of <code>kagentd mikrotik-setup</code>. Read them, then paste them into the router's terminal yourself. KAgent never pastes them. Lines marked (plan) are not in the documentation read: check them in the RouterOS manual first.</p>
      <pre className="net-pre" aria-label="Setup lines">{lines.join("\n")}</pre>
      <div className="row">
        <button onClick={() => void navigator.clipboard?.writeText(lines.join("\n")).then(() => setCopied(true))}>{copied ? "Copied" : "Copy"}</button>
        <button onClick={() => setLines(null)}>Hide</button>
      </div>
    </div>
  );
}

export function BlockingCard({ o, state, onAct, reload }: { o: Overview | null; state: RouterState; onAct: (a: Act) => void; reload: () => void }) {
  const [msg, setMsg] = useState("");
  const on = !!o?.blocking.enabled;
  const rules = o?.containment;
  const pause = async (minutes: number) => {
    setMsg("");
    try {
      await send.pause(minutes);
      reload();
    } catch (e) {
      setMsg(say(e));
    }
  };
  return (
    <Card id="blocking" title="Blocking" hint="Off by default. When it is on, KAgent can ask your router to block an address or quarantine a device, only after you press a button here or approve a card, and always for a limited time.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so nothing can be blocked.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer, so a block or a quarantine cannot be made now.</p>}
      {o && (
        <div className="net-stats">
          <Stat label="Switch" tone={on ? "ok" : "warn"}>{on ? "on" : "off"}</Stat>
          <Stat label="Block rule on the router" tone={rules?.block ? "ok" : rules ? "warn" : undefined}>{!rules ? "not read" : rules.block ? "found" : "missing: a block would cut nothing"}</Stat>
          <Stat label="Quarantine rule on the router" tone={rules?.quarantine ? "ok" : rules ? "warn" : undefined}>{!rules ? "not read" : rules.quarantine ? "found" : "missing: a quarantine would cut nothing"}</Stat>
          <Stat label="Caps">{o.blocking.caps.entries} at a time, {o.blocking.caps.perMinute} a minute, {o.blocking.caps.perHour} an hour</Stat>
          <Stat label="Detection">{o.pauseUntil ? `paused until ${new Date(o.pauseUntil * 1000).toLocaleTimeString()}` : "running"}</Stat>
        </div>
      )}
      <div className="row net-row">
        <button className={on ? "" : "primary"} data-act="switch" disabled={!o} onClick={() => onAct({ kind: "switch", enabled: !on })}>{on ? "Switch blocking off" : "Allow blocking..."}</button>
        {o?.pauseUntil ? <button data-act="resume" onClick={() => void pause(0)}>Resume detection</button> : <button data-act="pause" disabled={!o} onClick={() => void pause(60)}>Pause detection 1 hour</button>}
      </div>
      {msg && <p className="net-state bad" role="alert">{msg}</p>}
      <Setup />
    </Card>
  );
}

function when(b: Block): string {
  if (b.state === "unknown") return b.endReason ?? "";
  if (b.state === "ended") return `ended: ${b.endReason ?? "ended"}`;
  return left(b.secondsLeft);
}

export function Blocks({ blocks, devices, state, reload }: { blocks: Block[] | null; devices: Device[] | null; state: RouterState; reload: () => void }) {
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState("");
  const rows = blocks ?? [];
  const active = rows.filter((b) => (b.state ?? "active") === "active");
  const ended = rows.filter((b) => b.state === "ended");
  const unknown = rows.filter((b) => b.state === "unknown");
  const who = (b: Block) => {
    const d = (devices ?? []).find((x) => x.ip === b.target);
    const n = d ? d.name || d.hostname : "";
    return n ? `${b.target} (${n})` : b.target;
  };
  const undo = async (b: Block) => {
    setBusy(b.id);
    setErr("");
    try {
      await send.undo(b.id);
      reload();
    } catch (e) {
      setErr(say(e));
    } finally {
      setBusy("");
    }
  };
  const row = (b: Block) => (
    <div className={`net-grid-row${b.state === "ended" ? " ended" : ""}`} role="row" key={`${b.state}-${b.id}`} data-block={b.target} data-state={b.state ?? "active"}>
      <span title={b.target}>{who(b)}</span>
      <span title={b.reason}>{b.state === "unknown" ? <>not made by KAgent{b.reason ? <i className="hint"> ({b.reason})</i> : null}</> : b.reason}</span>
      <span className="net-sm">{b.kind === "quarantine" ? "quarantine" : "block"}</span>
      <span>{when(b)}</span>
      <span className="net-actions">
        {(b.state ?? "active") === "active" && (
          <button data-act="undo" disabled={busy === b.id} onClick={() => void undo(b)}>{b.kind === "quarantine" ? "Release" : "Undo"}</button>
        )}
        {b.state === "unknown" && <span className="hint">left alone: remove it on the router</span>}
      </span>
    </div>
  );
  return (
    <Card id="blocks" title={`Blocks${active.length ? ` (${active.length})` : ""}`} hint="What KAgent made at the router. Undo removes exactly that entry. Entries of its lists that someone else made are shown and left alone.">
      {state === "unset" && <p className="net-state warn" data-state="not-set-up">The router is not set up, so nothing is blocked by KAgent.</p>}
      {state === "down" && <p className="net-state warn" data-state="unreachable">The router does not answer: an undo cannot reach it now, and nothing is recorded as done.</p>}
      {err && <p className="net-state bad" role="alert" data-state="failed">{err}</p>}
      {blocks === null ? <p className="hint">Reading...</p> : rows.length === 0 ? (state === "up" ? <p className="hint" data-state="none">No block or quarantine.</p> : null) : (
        <div className="net-grid blocks" role="table" aria-label="Blocks">
          <div className="net-grid-row head" role="row"><span>Target</span><span>Reason</span><span className="net-sm">Kind</span><span>Ends in</span><span>Actions</span></div>
          {active.map(row)}
          {ended.map(row)}
          {unknown.map(row)}
        </div>
      )}
    </Card>
  );
}

function One({ list, rows, onAct }: { list: ListKey; rows: Entry[] | undefined; onAct: (a: Act) => void }) {
  const [value, setValue] = useState("");
  const title = LIST_NAMES[list];
  return (
    <div className="net-one" data-list={title}>
      <h4>{title} ({rows?.length ?? 0})</h4>
      {!rows || rows.length === 0 ? <p className="hint">empty</p> : (
        <ul className="net-list tight">
          {rows.map((e, i) => (
            <li key={i}>
              <span title={e.value}>{e.value}</span>
              {e.note && <span className="hint">{e.note}</span>}
              <button data-act="list-remove" aria-label={`Remove ${e.value}`} onClick={() => onAct({ kind: "listRemove", list, value: e.value })}>Remove</button>
            </li>
          ))}
        </ul>
      )}
      <form className="net-add" onSubmit={(ev) => { ev.preventDefault(); if (value.trim()) { onAct({ kind: "listAdd", list, value: value.trim(), note: "" }); setValue(""); } }}>
        <input value={value} maxLength={80} placeholder={list === "trusted" ? "address, range or name" : "address or range"} aria-label={`Add to ${title}`} onChange={(e) => setValue(e.target.value)} />
        <button type="submit" disabled={!value.trim()}>Add</button>
      </form>
    </div>
  );
}

export function ListsCard({ lists, state, onAct }: { lists: Lists | null; state: RouterState; onAct: (a: Act) => void }) {
  return (
    <Card id="lists" title="Lists" hint="The addresses KAgent trusts, never blocks and never quarantines. A change asks you first.">
      {state === "unset" ? <p className="net-state warn" data-state="not-set-up">The router is not set up: KAgent has no lists to apply yet.</p> : lists === null ? <p className="hint">Reading...</p> : (
        <div className="net-lists">
          <One list="trusted" rows={lists.trusted} onAct={onAct} />
          <One list="never_block" rows={lists.neverBlock} onAct={onAct} />
          <One list="never_quarantine" rows={lists.neverQuarantine} onAct={onAct} />
        </div>
      )}
    </Card>
  );
}
