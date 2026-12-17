// One server: its state, its command, its tools with the two switches, its log (mcp-client.md sections 4, 5 and 7).
import { useState } from "react";
import { Badge, GroupCard, Toggle, type BadgeTone } from "../ui";
import { asJson, mcpApi, type BulkChange, type BulkWhich, type McpServer, type McpTool, type ServerState, type TestResult } from "./api";
import Bulk from "./Bulk";
import SignIn from "./SignIn";

const TONE: Record<ServerState, BadgeTone> = { off: "neutral", idle: "neutral", starting: "accent", running: "ok", failed: "bad", "sign-in": "accent" };
/** What the card says of the change stream (mcp-client.md section 8.7). */
function streamLine(server: McpServer): string | null {
  switch (server.changeStream) {
    case "open":
      return "Listens for changes: a change in its tools is noticed at once.";
    case "none":
      return "No change stream (the server does not offer one).";
    case "connecting":
      return "Change stream: connecting...";
    case "ended":
      return `Change stream ended: ${server.changeStreamNote || "no reason given"}`;
    default:
      return null;
  }
}

const WORD: Record<ServerState, string> = { off: "off", idle: "stopped", starting: "starting", running: "running", failed: "failed", "sign-in": "sign in" };

function ToolRow({ server, tool, busy, onChange }: { server: string; tool: McpTool; busy: boolean; onChange: (body: { enabled?: boolean; readOnly?: boolean }) => void }) {
  return (
    <div className="mcp-tool" data-tool={tool.name} data-enabled={tool.enabled} data-changed={tool.changed}>
      <div className="mcp-tool-head">
        <span className="mcp-tool-name">{tool.name}</span>
        {tool.changed && <Badge tone="bad">changed since you enabled it</Badge>}
        {tool.refused && <Badge tone="neutral">not offered</Badge>}
        <div className="mcp-switches">
          <Toggle checked={tool.enabled} disabled={busy || !!tool.refused} label="Enabled" title={`${server} ${tool.name} enabled`} onChange={(enabled) => onChange({ enabled })} />
          <Toggle checked={tool.readOnly} disabled={busy || !!tool.refused} label="Read-only" title={`${server} ${tool.name} read-only`} onChange={(readOnly) => onChange({ readOnly })} />
        </div>
      </div>
      {tool.refused ? (
        <p className="mcp-error">{tool.refused}</p>
      ) : tool.changed ? (
        <div className="mcp-changed">
          <div>
            <h4>You accepted</h4>
            <p>{tool.acceptedDescription || "(nothing)"}</p>
          </div>
          <div>
            <h4>It says now</h4>
            <p>{tool.description || "(nothing)"}</p>
          </div>
        </div>
      ) : (
        <p className="mcp-desc">{tool.description || "(no description)"}</p>
      )}
      <div className="mcp-hints">
        <span>The server says: {tool.readOnlyHint === null ? "no read-only hint" : tool.readOnlyHint ? "read-only" : "not read-only"}{tool.destructiveHint ? ", destructive" : ""}. KAgent does not rely on it: this is yours to mark.</span>
      </div>
    </div>
  );
}

interface Props {
  server: McpServer;
  busy: boolean;
  onEnabled: (on: boolean) => void;
  onRestart: () => void;
  onRemove: () => void;
  onTool: (tool: string, body: { enabled?: boolean; readOnly?: boolean }) => void;
  onBulkList: (which: BulkWhich) => Promise<BulkChange[]>;
  onBulkApply: (which: BulkWhich) => Promise<void>;
  /** Read the view again (after a sign-in step). */
  onChanged?: () => void;
}

export default function ServerCard({ server, busy, onEnabled, onRestart, onRemove, onTool, onBulkList, onBulkApply, onChanged }: Props) {
  const [log, setLog] = useState(false);
  const [json, setJson] = useState(false);
  const [copied, setCopied] = useState("");
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<TestResult | null>(null);
  const remote = server.type === "http";
  const test = async () => {
    setTesting(true);
    setResult(null);
    try {
      setResult(await mcpApi.test({ name: server.name }));
    } catch (e) {
      setResult({ ok: false, error: e instanceof Error ? e.message : String(e) });
    } finally {
      setTesting(false);
    }
  };
  const copy = () => {
    setJson(true);
    try {
      void navigator.clipboard.writeText(asJson(server)).then(
        () => setCopied("Copied. Every secret is <token>."),
        () => setCopied("Select the text and copy it. Every secret is <token>."),
      );
    } catch {
      setCopied("Select the text and copy it. Every secret is <token>.");
    }
  };
  return (
    <GroupCard>
      <section data-server={server.name} data-state={server.state}>
        <div className="mcp-server-head">
          <h3>{server.name}</h3>
          <Badge tone={TONE[server.state]}>{WORD[server.state]}</Badge>
          <div className="mcp-actions">
            <Toggle checked={server.enabled} disabled={busy} title={`${server.name} on or off`} onChange={onEnabled} />
            {remote && (
              <button type="button" disabled={busy || testing} onClick={() => void test()}>
                {testing ? "Testing..." : "Test"}
              </button>
            )}
            <button type="button" disabled={busy || !server.enabled} onClick={onRestart}>
              {remote ? "Reconnect" : "Restart"}
            </button>
            <button type="button" disabled={busy} onClick={copy}>
              Copy as JSON
            </button>
            <button type="button" disabled={busy} onClick={() => setLog(!log)}>
              {log ? "Hide log" : "Log"}
            </button>
            <button type="button" className="danger" disabled={busy} onClick={onRemove}>
              Remove
            </button>
          </div>
        </div>
        {remote ? (
          <>
            <code className="mcp-cmd">{server.url}</code>
            <div className="hint">
              {server.auth === "oauth" ? "Signs in (OAuth). " : ""}Headers: {server.headers?.length ? server.headers.map((h) => `${h} <set>`).join(", ") : "none"}.{server.local ? " On my network." : ""}
            </div>
            <SignIn server={server} busy={busy} onChanged={onChanged ?? (() => {})} />
            {streamLine(server) && (
              <div className="hint" data-change-stream={server.changeStream}>
                {streamLine(server)}
              </div>
            )}
          </>
        ) : (
          <>
            <code className="mcp-cmd">{[server.command, ...server.args].join(" ")}</code>
            <div className="hint">
              Folder: {server.cwd || "your home folder"}. Variables: {server.env.length ? server.env.join(", ") : "none"}.
            </div>
          </>
        )}
        {result && (
          <p className={result.ok ? "mcp-test" : "mcp-error"} role={result.ok ? "status" : "alert"} data-test={result.ok ? "ok" : "failed"}>
            {result.ok ? `Connected: ${result.serverName || "(no name)"} ${result.serverVersion || ""} over ${result.transport}, ${result.tools} tools. Nothing was changed.` : result.error}
          </p>
        )}
        {json && (
          <>
            <pre className="mcp-json" aria-label={`${server.name} as JSON`}>{asJson(server)}</pre>
            {copied && <p className="hint">{copied}</p>}
          </>
        )}
        {server.error && server.state !== "sign-in" && (
          <p className="mcp-error" role="alert">
            {server.error}
          </p>
        )}
        {server.tools.length > 0 && <Bulk server={server.name} busy={busy} count={server.tools.length} onList={onBulkList} onApply={onBulkApply} />}
        {server.tools.length === 0 ? (
          <p className="hint">{server.state === "running" ? "This server lists no tools." : "No tools are listed until the server runs."}</p>
        ) : (
          server.tools.map((tool) => <ToolRow key={tool.name} server={server.name} tool={tool} busy={busy} onChange={(body) => onTool(tool.name, body)} />)
        )}
        {log && <pre className="mcp-log" aria-label={`${server.name} log`}>{server.log.length ? server.log.join("\n") : "(the log is empty)"}</pre>}
      </section>
    </GroupCard>
  );
}
