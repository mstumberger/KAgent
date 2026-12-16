// "Open in a terminal" (coders.md section 7.4): the owner's click opens his terminal in the conversation's folder with the
// interactive line of its tool. Only this click reaches the route; the daemon says why when it cannot (in use, folder gone).
import { useState } from "react";
import { ApiError } from "../../api";
import { codersApi } from "./api";

const TOOLS = ["claude", "codex"];

export default function OpenTerminal({ tool, sessionId, disabled, reason }: { tool: string; sessionId: string; disabled?: boolean; reason?: string }) {
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  if (!TOOLS.includes(tool)) return null;
  return (
    <span className="cd-open-terminal">
      <button
        type="button"
        disabled={busy || disabled}
        title={disabled ? reason : `Continue this conversation in your terminal`}
        aria-label={`Open ${sessionId.slice(0, 8)} in a terminal`}
        onClick={() => {
          setBusy(true);
          setSaid(null);
          codersApi
            .terminal(tool, sessionId)
            .then((r) => setSaid({ ok: true, text: `Opened in ${r.terminal}.` }))
            .catch((e: unknown) => setSaid({ ok: false, text: e instanceof ApiError || e instanceof Error ? e.message : String(e) }))
            .finally(() => setBusy(false));
        }}
      >
        Open in a terminal
      </button>
      {said && (
        <span className="cd-terminal-said" role="status" data-ok={String(said.ok)}>
          {said.text}
        </span>
      )}
    </span>
  );
}
