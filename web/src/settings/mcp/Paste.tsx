// "Paste a config" (mcp-client.md section 8.4): the usual JSON, a preview with the values masked, and nothing added before Confirm.
import { useState } from "react";
import { mcpApi, type PastePreview } from "./api";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function Paste({ busy, onCancel, onConfirm }: { busy: boolean; onCancel: () => void; onConfirm: (text: string, rename: Record<string, string>) => Promise<string | null> }) {
  const [text, setText] = useState("");
  const [rename, setRename] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<PastePreview | null>(null);
  const [problem, setProblem] = useState("");
  const look = async (names: Record<string, string>) => {
    setProblem("");
    try {
      setPreview(await mcpApi.paste(text, names));
    } catch (e) {
      setPreview(null);
      setProblem(why(e));
    }
  };
  const edit = (next: string) => {
    setText(next);
    setPreview(null);
    setProblem("");
  };
  const confirm = async () => {
    const failed = await onConfirm(text, rename);
    if (failed) setProblem(failed);
  };
  return (
    <div className="mcp-form" data-kind="paste">
      <label className="ui-field">
        <span className="ui-field-label">Config</span>
        <textarea className="hk-mono" rows={9} value={text} aria-label="Pasted config" placeholder={'{"mcpServers": {"name": {"type": "http", "url": "https://...", "headers": {"Authorization": "Bearer ..."}}}}'} onChange={(e) => edit(e.target.value)} />
        <span className="hint">The JSON an MCP client uses. Nothing is added before you confirm. A ${"{VAR}"} in a value is not expanded: replace it.</span>
      </label>
      {problem && (
        <p className="mcp-error" role="alert">
          {problem}
        </p>
      )}
      {preview && (
        <div className="mcp-preview" aria-label="Preview">
          {preview.servers.map((p) => (
            <div className="mcp-preview-item" key={p.original} data-preview={p.original}>
              <div className="mcp-server-head">
                <h3>{p.name}</h3>
                <span className="hint">{p.type === "http" ? "a server at an address" : "a program on this machine"}</span>
              </div>
              <code className="mcp-cmd">{p.type === "http" ? p.url : [p.command, ...p.args].join(" ")}</code>
              <div className="hint">
                {p.type === "http" ? `Headers: ${p.headers.length ? p.headers.map((h) => `${h} = ******`).join(", ") : "none"}.` : `Variables: ${p.env.length ? p.env.map((h) => `${h} = ******`).join(", ") : "none"}.`}
                {p.local && " On my network: ticked, because the address is local."}
              </div>
              {p.placeholders.length > 0 && (
                <p className="mcp-error" role="alert">
                  This value contains a placeholder: replace it ({p.placeholders.join(", ")}).
                </p>
              )}
              {p.ignored.length > 0 && <p className="hint">ignored: {p.ignored.join(", ")}</p>}
              {p.problems.map((m) => (
                <p className="mcp-error" role="alert" key={m}>
                  {m}
                </p>
              ))}
              {p.suggestedName && (
                <button
                  type="button"
                  onClick={() => {
                    const next = { ...rename, [p.original]: p.suggestedName as string };
                    setRename(next);
                    void look(next);
                  }}
                >
                  Use the name {p.suggestedName}
                </button>
              )}
            </div>
          ))}
        </div>
      )}
      <div className="mcp-actions" style={{ marginLeft: 0 }}>
        <button type="button" disabled={busy || !text.trim()} onClick={() => void look(rename)}>
          Preview
        </button>
        <button className="primary" type="button" disabled={busy || !preview?.ok} onClick={() => void confirm()}>
          Confirm and add
        </button>
        <button type="button" disabled={busy} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}
