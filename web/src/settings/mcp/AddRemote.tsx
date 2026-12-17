// The form that adds a server at an address (mcp-client.md section 8.4): name, URL, header rows with masked values, the tick, Test, Save.
import { useState } from "react";
import { isLocalAddress, mcpApi, remoteProblem, type NewRemote, type TestResult } from "./api";

interface Row {
  name: string;
  value: string;
}

export default function AddRemote({ busy, serverError, onCancel, onAdd }: { busy: boolean; serverError?: string; onCancel: () => void; onAdd: (s: NewRemote) => void }) {
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [rows, setRows] = useState<Row[]>([{ name: "Authorization", value: "" }]);
  const [ticked, setTicked] = useState(false);
  const [oauth, setOauth] = useState(false);
  const [shown, setShown] = useState(false);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<TestResult | null>(null);
  const forced = isLocalAddress(url);
  const local = ticked || forced;
  const problem = remoteProblem(name, url, oauth ? [] : rows);
  const body = (): NewRemote => ({
    name,
    type: "http",
    url: url.trim(),
    headers: oauth ? {} : Object.fromEntries(rows.filter((r) => r.name.trim()).map((r) => [r.name.trim(), r.value])),
    local,
    ...(oauth ? { auth: "oauth" as const } : {}),
  });
  const setRow = (i: number, patch: Partial<Row>) => {
    setRows(rows.map((r, j) => (j === i ? { ...r, ...patch } : r)));
    setResult(null);
  };
  const test = async () => {
    setShown(true);
    if (problem) return;
    setTesting(true);
    setResult(null);
    try {
      setResult(await mcpApi.test(body()));
    } catch (e) {
      setResult({ ok: false, error: e instanceof Error ? e.message : String(e) });
    } finally {
      setTesting(false);
    }
  };
  const save = () => {
    setShown(true);
    if (problem) return;
    onAdd(body());
  };
  return (
    <div className="mcp-form" data-kind="remote">
      <p className="mcp-warning" role="note">
        A server at an address is somebody else's program on somebody else's computer. What it says about its tools, and what it returns, is untrusted text. Your token is sent to this address and nowhere else, and is kept in a file only you can read.
      </p>
      <label className="ui-field">
        <span className="ui-field-label">Name</span>
        <input value={name} aria-label="Server name" onChange={(e) => setName(e.target.value)} />
        <span className="hint">Part of every tool name: mcp__name__tool.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Address</span>
        <input className="hk-mono" value={url} aria-label="Server address" placeholder="https://example.com/mcp" onChange={(e) => { setUrl(e.target.value); setResult(null); }} />
        <span className="hint">https:// only (http:// for this computer). A token never goes in the address: use a header.</span>
      </label>
      <div className="ui-field" role="radiogroup" aria-label="How KAgent signs in">
        <span className="ui-field-label">Sign-in</span>
        <label className="chip" style={{ alignSelf: "flex-start" }}>
          <input type="radio" name="mcp-auth" checked={!oauth} aria-label="A token in a header" onChange={() => { setOauth(false); setResult(null); }} /> A token in a header
        </label>
        <label className="chip" style={{ alignSelf: "flex-start" }}>
          <input type="radio" name="mcp-auth" checked={oauth} aria-label="Sign in with the browser (OAuth)" onChange={() => { setOauth(true); setResult(null); }} /> Sign in with the browser (OAuth)
        </label>
        {oauth && (
          <span className="hint" data-note="oauth">
            After you save, press Sign in on the server's card. KAgent shows where the server sends you before your browser opens there; the tokens are kept in your keyring, never shown.
          </span>
        )}
      </div>
      {!oauth && (
      <div className="ui-field">
        <span className="ui-field-label">Headers</span>
        {rows.map((r, i) => (
          <div className="mcp-header-row" key={i}>
            <input className="hk-mono" value={r.name} aria-label={`Header name ${i + 1}`} placeholder="Authorization" onChange={(e) => setRow(i, { name: e.target.value })} />
            <input className="hk-mono" type="password" autoComplete="off" value={r.value} aria-label={`Header value ${i + 1}`} placeholder="Bearer ..." onChange={(e) => setRow(i, { value: e.target.value })} />
            <button type="button" aria-label={`Remove header ${i + 1}`} onClick={() => setRows(rows.filter((_, j) => j !== i))}>
              Remove
            </button>
          </div>
        ))}
        <div>
          <button type="button" onClick={() => setRows([...rows, { name: "", value: "" }])}>
            Add a header
          </button>
        </div>
        <span className="hint">The value is kept in a file only you can read and is never shown again.</span>
      </div>
      )}
      <label className="chip" style={{ alignSelf: "flex-start" }}>
        <input type="checkbox" checked={local} disabled={forced} aria-label="This server is on my network" onChange={(e) => setTicked(e.target.checked)} /> This server is on my network
      </label>
      {forced && (
        <p className="hint" role="note" data-note="local">
          This address is on this computer or your network, so the box is ticked: KAgent may connect to it. It would refuse a public name that points here.
        </p>
      )}
      {shown && problem && (
        <p className="mcp-error" role="alert">
          {problem}
        </p>
      )}
      {serverError && (
        <p className="mcp-error" role="alert">
          {serverError}
        </p>
      )}
      {result && (
        <p className={result.ok ? "mcp-test" : "mcp-error"} role={result.ok ? "status" : "alert"} data-test={result.ok ? "ok" : "failed"}>
          {result.ok ? `Connected: ${result.serverName || "(no name)"} ${result.serverVersion || ""} over ${result.transport}, ${result.tools} tools. Nothing was saved or switched on.` : result.error}
        </p>
      )}
      <div className="mcp-actions" style={{ marginLeft: 0 }}>
        <button type="button" disabled={busy || testing} onClick={() => void test()}>
          {testing ? "Testing..." : "Test"}
        </button>
        <button className="primary" type="button" disabled={busy} onClick={save}>
          Save and connect
        </button>
        <button type="button" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}
