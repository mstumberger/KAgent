// Settings -> MCP servers, the code graph (mcp-client.md section 10.7): coograph's server per project. The switch, the checkout folder,
// the state of every project, and the owner's commands to install it (KAgent runs neither). The agent cannot change any of it.
import { useEffect, useState } from "react";
import { Badge, GroupCard, Row, Toggle, type BadgeTone } from "../ui";
import type { CodeGraphProject, CodeGraphView } from "./api";

const TONE: Record<CodeGraphProject["state"], BadgeTone> = {
  indexed: "ok",
  running: "ok",
  "not approved": "neutral",
  declined: "neutral",
  "link outside": "bad",
  refused: "bad",
  failed: "bad",
};

const INSTALL = "git clone https://github.com/paullukic/coograph ~/tools/coograph";

export default function CodeGraphCard({
  view,
  busy,
  onSave,
}: {
  view: CodeGraphView | null;
  busy: boolean;
  onSave: (patch: { enabled?: boolean; checkout?: string; allowLinks?: string[] }, done: string) => void;
}) {
  const [checkout, setCheckout] = useState("");
  const saved = view?.checkout ?? "";
  useEffect(() => {
    setCheckout(saved);
  }, [saved]);

  const problem = !view ? "" : view.uv === null ? "uv not found on the daemon's PATH: nothing is offered until it is installed." : view.checkoutError ? `Checkout not valid: ${view.checkoutError}` : "";
  return (
    <GroupCard
      title="Code graph"
      description="coograph's code-graph server, one per project: a conversation in a project can ask who calls, imports or tests something before it reads files. Indexing a project is asked once and writes .code-graph/ into it."
    >
      <Row label="Use the code graph" hint="Off: no server starts and no tool is offered. The agent cannot change this.">
        <Toggle
          checked={view?.enabled ?? false}
          disabled={busy || !view}
          title="Use the code graph"
          onChange={(on) => onSave({ enabled: on, checkout: checkout.trim() }, on ? "Code graph on" : "Code graph off")}
        />
      </Row>
      <label className="ui-field">
        <span className="ui-field-label">Checkout of coograph</span>
        <input className="hk-mono" value={checkout} aria-label="Checkout of coograph" placeholder="/home/you/tools/coograph" onChange={(e) => setCheckout(e.target.value)} />
        <span className="hint">An absolute folder that holds .github/code-graph/server.py and requirements.txt.</span>
      </label>
      <div className="mcp-actions" style={{ marginLeft: 0, marginBottom: 8 }}>
        <button type="button" disabled={busy || !view || checkout.trim() === saved} onClick={() => onSave({ checkout: checkout.trim() }, "Saved the checkout")}>
          Save the folder
        </button>
      </div>
      {problem && (
        <p className="mcp-error" role="alert">
          {problem}
        </p>
      )}
      <p className="mcp-desc">To install it yourself (KAgent runs neither command):</p>
      <code className="mcp-cmd">{INSTALL}</code>
      <code className="mcp-cmd">uv: see https://docs.astral.sh/uv/ (it fetches the Python packages on the first start)</code>
      {(view?.projects ?? []).map((p) => (
        <div className="mcp-tool" key={p.folder}>
          <div className="mcp-tool-head">
            <span className="mcp-tool-name">{p.folder}</span>
            <Badge tone={TONE[p.state] ?? "neutral"}>{p.state}</Badge>
            {(p.state === "link outside" || p.state === "refused") && view && !view.allowLinks.includes(p.folder) && (
              <div className="mcp-actions">
                <button type="button" disabled={busy} onClick={() => onSave({ allowLinks: [...view.allowLinks, p.folder] }, `Allowed ${p.folder}`)}>
                  Allow this folder
                </button>
              </div>
            )}
          </div>
          {p.note && <p className="mcp-desc">{p.note}</p>}
        </div>
      ))}
    </GroupCard>
  );
}
