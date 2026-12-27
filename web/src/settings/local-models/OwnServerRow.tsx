// The owner's own llama-server on the machine card (local-models.md section 13.1a): that it runs, where, and one click to use it as a
// provider. Everything the daemon says is shown as text; nothing is sent to that server before the click.
import type { NewProvider } from "../../api";
import { Badge, Row, type BadgeTone } from "../ui";
import { ownServerProvider, type OwnServer } from "./api";

const STATE: Record<OwnServer["state"], { label: string; tone: BadgeTone }> = {
  running: { label: "Running (your own server)", tone: "ok" },
  noPort: { label: "Started, no port seen yet", tone: "warn" },
  stopped: { label: "Your service is stopped", tone: "neutral" },
};

export default function OwnServerRow({ server, busy, onUse }: { server: OwnServer; busy: boolean; onUse: (p: NewProvider) => void }) {
  const s = STATE[server.state];
  const offer = ownServerProvider(server);
  return (
    <Row label="llama.cpp" hint={server.unit ?? undefined} stacked>
      <div className="lm-own-server" data-own-server={server.state}>
        <Badge tone={s.tone}>{s.label}</Badge>
        <p className="hint">{server.text}</p>
        {offer && (
          <button type="button" disabled={busy} title="Adds it in Settings, Models, and reads its list of models" onClick={() => onUse(offer)}>
            Use this server
          </button>
        )}
      </div>
    </Row>
  );
}
