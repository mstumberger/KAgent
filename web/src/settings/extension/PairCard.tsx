// Settings -> Browser -> Pair an extension (extension.md section 5.1): a six digit code for two minutes, the list of paired extensions
// with Revoke, and the switch that closes the door. The keys themselves are never shown: only who holds one.
import { useEffect, useState } from "react";
import { events } from "../../events";
import { useStore } from "../../store";
import { Badge, Confirm, GroupCard, Row, Toggle } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { extensionApi, type ExtensionStatus, type PairedKey, type PairingCode } from "./api";
import "./extension.css";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

function when(iso: string | null): string {
  if (!iso) return "never";
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}

/** Seconds left of a code, 0 when it is over. */
function left(code: PairingCode | null, now: number): number {
  return code ? Math.max(0, Math.ceil((new Date(code.expiresAt).getTime() - now) / 1000)) : 0;
}

export function PairCard() {
  const settings = useStore().state?.settings;
  const { report, save } = useSettingPatch();
  const [status, setStatus] = useState<ExtensionStatus | null>(null);
  const [code, setCode] = useState<PairingCode | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const [working, setWorking] = useState(false);
  const [revoking, setRevoking] = useState<PairedKey | null>(null);
  const enabled = settings?.extension?.enabled !== false;
  const seconds = left(code, now);
  // A code that was used (the daemon no longer has one waiting) or has run out leaves the screen: derived, not stored.
  const shown = code !== null && seconds > 0 && status?.pairing != null;

  // The list when the card opens and after every extensionChanged event (a pairing from the extension, a revoke in another window).
  useEffect(() => {
    let open = true;
    const read = () =>
      extensionApi.status().then(
        (s) => {
          if (open) setStatus(s);
        },
        () => {},
      );
    read();
    const off = events.on((ev) => {
      if (ev.type === "extensionChanged") void read();
    });
    return () => {
      open = false;
      off();
    };
  }, []);

  // The countdown of a code: once a second while there is one.
  useEffect(() => {
    if (!code) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => {
      clearInterval(timer);
    };
  }, [code]);

  const showCode = async () => {
    setWorking(true);
    try {
      const made = await extensionApi.pairingCode();
      setStatus(await extensionApi.status());
      setNow(Date.now());
      setCode(made);
    } catch (e) {
      report(`No code: ${reason(e)}`, true);
    } finally {
      setWorking(false);
    }
  };

  const revoke = async (key: PairedKey) => {
    setRevoking(null);
    try {
      await extensionApi.revoke(key.id);
      setStatus(await extensionApi.status());
      report(`Revoked ${key.name}`);
    } catch (e) {
      report(`Revoke failed: ${reason(e)}`, true);
    }
  };

  const keys = status?.keys ?? [];
  return (
    <GroupCard title="Pair an extension" description="The KAgent extension for Brave, Chrome or Firefox sends what you select on a page to KAgent: as a ticket, a conversation or a memory to review. It gets a key that can do three things only: send a capture, list the project names, and read the state of what it sent.">
      <Row label="Allow the extension" hint="Off: pairing and every capture are refused. The agent cannot change this switch.">
        <Toggle title="Allow the extension" checked={enabled} disabled={!settings} onChange={(checked) => void save("extension", { enabled: checked })} />
      </Row>
      {shown && code && (
        <div className="ext-code" role="status">
          <span className="ext-code-digits" aria-label={`Pairing code ${code.code.split("").join(" ")}`}>
            {code.code}
          </span>
          <span className="hint">
            Type it in the extension's options. Good for {seconds} second{seconds === 1 ? "" : "s"}, once.
          </span>
        </div>
      )}
      <div className="row">
        <button type="button" disabled={working || !enabled} onClick={() => void showCode()}>
          Show a code
        </button>
        {status && <span className="hint">Extension id {status.extensionId}</span>}
      </div>
      <p className="hint">Firefox: pair again after a new profile or a reinstall.</p>
      {keys.length === 0 ? (
        <p className="hint">No extension is paired.</p>
      ) : (
        <ul className="ext-keys" aria-label="Paired extensions">
          {keys.map((k) => (
            <li key={k.id} className="ext-key" data-key={k.id}>
              <span className="ext-key-text">
                <span>
                  {k.name} <Badge tone="ok">paired</Badge>
                </span>
                <code>{k.extensionId}</code>
                <span className="hint">
                  Created {when(k.createdAt)}. Last used {when(k.lastUsedAt)}.
                </span>
              </span>
              <button type="button" className="danger" onClick={() => setRevoking(k)}>
                Revoke
              </button>
            </li>
          ))}
        </ul>
      )}
      {revoking && (
        <Confirm
          title={`Revoke ${revoking.name}?`}
          body="Its key stops working at once. The extension has to be paired again with a new code."
          confirmLabel="Revoke"
          danger
          onConfirm={() => void revoke(revoking)}
          onCancel={() => setRevoking(null)}
        />
      )}
    </GroupCard>
  );
}
