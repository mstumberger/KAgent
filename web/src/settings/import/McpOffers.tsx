// The MCP step of the guide (import.md section 8): servers at an address that other agents have configured. Read on the owner's
// press only, connects to nothing, shows no value: a header's value is copied from the other agent's file when the owner confirms.
import { useState } from "react";
import { Badge, GroupCard } from "../ui";
import { importApi, type McpChoice, type McpOffer, type McpScan } from "./api";

// A text as it is, with what cannot be seen made visible: line breaks, tabs, control characters, zero-width and bidirectional marks.
const HIDDEN = /[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufeff]/g;
export function visible(text: string): string {
  return text.replace(HIDDEN, (c) => {
    if (c === "\n") return "\u23ce";
    if (c === "\t") return "\u21e5";
    return `<U+${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}>`;
  });
}

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Draft {
  name: string;
  local: boolean;
  values: Record<string, string>;
}

function Offer({ offer, onAdded }: { offer: McpOffer; onAdded: (name: string) => void }) {
  const [now, setNow] = useState(offer);
  const [draft, setDraft] = useState<Draft>({ name: offer.name, local: offer.local, values: {} });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const body = (d: Draft): McpChoice => ({ key: offer.key, name: d.name, local: d.local, values: d.values });
  const look = async (d: Draft) => {
    setDraft(d);
    setError("");
    try {
      setNow(await importApi.mcpCheck(body(d)));
    } catch (e) {
      setError(why(e));
    }
  };
  const add = async () => {
    setBusy(true);
    setError("");
    try {
      const r = await importApi.mcpAdd(body(draft));
      onAdded(r.added[0] ?? draft.name);
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const needValue = now.placeholders.length > 0;
  const program = now.type === "stdio";
  return (
    <div className="imp-offer" data-mcp-offer={offer.key} data-ok={now.ok}>
      <div className="imp-offer-head">
        <label className="ui-field" style={{ margin: 0 }}>
          <span className="ui-field-label">Name</span>
          <input type="text" aria-label={`Name for ${offer.original}`} value={draft.name} onChange={(e) => setDraft({ ...draft, name: e.target.value })} onBlur={() => void look(draft)} />
        </label>
        <span className="hint">{offer.where}{now.original !== draft.name ? ` (called ${now.original} there)` : ""}</span>
      </div>
      {program ? (
        <>
          <ol className="imp-args" data-command aria-label="Command and arguments">
            {[now.command ?? "", ...(now.args ?? [])].map((a, i) => (
              <li key={i} data-arg={i}>
                <span className="hint">{i === 0 ? "command" : `argument ${i}`}</span> <code className="mcp-cmd">"{visible(a)}"</code>
              </li>
            ))}
          </ol>
          <div className="hint" data-cwd>
            Working folder: {now.cwd ? `"${visible(now.cwd)}"` : "your home folder (none given)"}
          </div>
          {(now.argWarnings ?? []).map((w) => (
            <p className="imp-error" role="note" key={w} data-arg-warning>
              {w}
            </p>
          ))}
          {(now.loadEnv ?? []).map((v) => (
            <div key={v.name} data-load-env={v.name}>
              <p className="imp-error" role="note">
                {v.warning}.
              </p>
              <code className="mcp-cmd">
                {v.name}="{visible(v.value)}"
              </code>
            </div>
          ))}
          <div className="hint">Variables: {(now.env ?? []).length ? (now.env ?? []).join(", ") : "none"}.</div>
          <p className="hint" data-warning="program">
            This starts a program on your computer. It is added OFF. Switch it on in Settings, MCP servers, when you trust it.
            {(now.env ?? []).length > 0 ? " The value of each variable will be copied from the other agent's file into KAgent's secret file (mcp.secret). It is not shown here." : ""}
          </p>
        </>
      ) : (
        <>
          <code className="mcp-cmd">{now.url}</code>
          <div className="hint">Headers: {now.headers.length ? now.headers.join(", ") : "none"}.</div>
        </>
      )}
      {!program && now.headers.length > 0 && (
        <p className="hint" data-warning="copied">
          The value of each header will be copied from the other agent's file into KAgent's secret file (mcp.secret). It is not shown here.
        </p>
      )}
      {!program && now.needsLocal && (
        <label className="imp-tick">
          <input type="checkbox" checked={draft.local} aria-label={`${offer.original} is on my network`} onChange={(e) => void look({ ...draft, local: e.target.checked })} />
          <span>This server is on my network (its address is on this computer or a local network)</span>
        </label>
      )}
      {now.placeholders.map((p) => (
        <label className="ui-field" key={p.header} data-placeholder={p.header}>
          <span className="ui-field-label">Needs a value: {p.header} (from {p.vars.join(", ") || "a variable"})</span>
          <input
            type="password"
            autoComplete="off"
            aria-label={`Value for ${p.header}`}
            value={draft.values[p.header] ?? ""}
            onChange={(e) => setDraft({ ...draft, values: { ...draft.values, [p.header]: e.target.value } })}
            onBlur={() => void look(draft)}
          />
          <span className="hint">KAgent expands nothing: type the value. It is kept in the secret file and never shown again.</span>
        </label>
      ))}
      {now.ignored.length > 0 && <p className="hint">ignored: {now.ignored.join(", ")}</p>}
      {now.problems.map((m) => (
        <p className="imp-error" role="alert" key={m}>
          {m}
        </p>
      ))}
      {error && (
        <p className="imp-error" role="alert">
          {error}
        </p>
      )}
      <div className="imp-actions">
        <button className="primary" type="button" disabled={busy || !now.ok} onClick={() => void add()}>
          {needValue ? "Give a value, then confirm" : program ? "Confirm and add (off)" : "Confirm and add"}
        </button>
      </div>
    </div>
  );
}

export default function McpOffers() {
  const [scan, setScan] = useState<McpScan | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [added, setAdded] = useState<string[]>([]);
  const look = async () => {
    setBusy(true);
    setError("");
    try {
      setScan(await importApi.mcp());
    } catch (e) {
      setError(why(e));
    } finally {
      setBusy(false);
    }
  };
  const offers = (scan?.entries ?? []).filter((o): o is McpOffer => o !== null);
  return (
    <GroupCard title="MCP servers of other agents" description="Servers at an address that Claude Code has configured, and the servers of ZCode (a program of ZCode is added off). Nothing is read until you press the button, nothing connects or starts, and nothing is added until you confirm each one. Every tool of an added server is off.">
      <div className="imp-actions" style={{ marginTop: 0 }}>
        <button type="button" disabled={busy} onClick={() => void look()}>
          {scan ? "Look again" : "Look for MCP servers"}
        </button>
      </div>
      {error && (
        <p className="imp-error" role="alert">
          {error}
        </p>
      )}
      {added.map((n) => (
        <p className="hint" role="status" key={n} data-added={n}>
          <Badge tone="ok">added</Badge> {n} is added with every tool off. Switch it and its tools on in Settings, MCP servers.
        </p>
      ))}
      {scan?.files.filter((f) => f.error).map((f) => (
        <p className="imp-error" key={f.path}>
          {f.path} {f.error}
        </p>
      ))}
      {scan && offers.length === 0 && <p className="hint">No server at an address was found.</p>}
      {scan && scan.programs > 0 && <p className="hint">{scan.programs} more start a program on this computer: add those with Paste a config in Settings, MCP servers.</p>}
      {offers.map((o) => (
        <Offer
          key={o.key}
          offer={o}
          onAdded={(n) => {
            setAdded((a) => [...a, n]);
            void look();
          }}
        />
      ))}
    </GroupCard>
  );
}
