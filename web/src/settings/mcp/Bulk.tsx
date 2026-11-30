// The two bulk buttons of a server (mcp-client.md section 8.4): each lists the tools it would switch on and marks none read-only.
import { useState } from "react";
import type { BulkChange, BulkWhich } from "./api";

const LABEL: Record<BulkWhich, string> = { "read-only-hinted": "Switch on the ones hinted read-only", all: "Switch on all" };

export default function Bulk({ server, busy, count, onList, onApply }: { server: string; busy: boolean; count: number; onList: (which: BulkWhich) => Promise<BulkChange[]>; onApply: (which: BulkWhich) => Promise<void> }) {
  const [open, setOpen] = useState<{ which: BulkWhich; list: BulkChange[] } | null>(null);
  const ask = async (which: BulkWhich) => {
    setOpen({ which, list: await onList(which) });
  };
  return (
    <div className="mcp-bulk" data-bulk={server}>
      <div className="mcp-actions" style={{ marginLeft: 0 }}>
        {(["read-only-hinted", "all"] as BulkWhich[]).map((w) => (
          <button key={w} type="button" disabled={busy || count === 0} onClick={() => void ask(w)}>
            {LABEL[w]}
          </button>
        ))}
      </div>
      {open && (
        <div className="mcp-bulk-list" role="group" aria-label="Tools to switch on">
          {open.list.length === 0 ? (
            <p className="hint">Nothing to switch on.</p>
          ) : (
            <>
              <p className="hint">
                These {open.list.length} tools will be switched on. None is marked read-only: that stays your mark, tool by tool. The hint is what the server claims.
              </p>
              {open.list.map((c) => (
                <div className="mcp-bulk-item" key={c.name} data-bulk-tool={c.name}>
                  <span className="mcp-tool-name">{c.name}</span>
                  <span className="hint">{c.readOnlyHint === null ? "no hint" : c.readOnlyHint ? "hinted read-only" : "hinted not read-only"}</span>
                  <span className="mcp-desc">{c.description || "(no description)"}</span>
                </div>
              ))}
            </>
          )}
          <div className="mcp-actions" style={{ marginLeft: 0 }}>
            {open.list.length > 0 && (
              <button
                className="primary"
                type="button"
                disabled={busy}
                onClick={() => {
                  const which = open.which;
                  setOpen(null);
                  void onApply(which);
                }}
              >
                Switch on {open.list.length}
              </button>
            )}
            <button type="button" onClick={() => setOpen(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
