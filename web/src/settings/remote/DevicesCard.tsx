// The Paired devices (remote.md section 7.5): name, when it was paired, when it was last seen, whether it is connected now, and the revoke
// of one behind a question (remote.md section 10.1, ui-settings.md section 28).
import { useEffect, useRef, useState } from "react";
import { Badge, Confirm, GroupCard } from "../ui";
import { useSettingPatch } from "../useSettingPatch";
import { reason, remoteApi, when, type PairedDevice, type RemoteView, type Revoked } from "./api";

const count = (n: number, what: string) => `${n} ${what}${n === 1 ? "" : "s"}`;

function done(name: string, { stoppedTurns, stoppedRuns }: Revoked) {
  const stopped = [stoppedTurns > 0 && count(stoppedTurns, "turn"), stoppedRuns > 0 && count(stoppedRuns, "run")].filter(Boolean);
  return stopped.length ? `Revoked ${name}, stopped ${stopped.join(" and ")}` : `Revoked ${name}`;
}

export default function DevicesCard({ view, reload }: { view: RemoteView; reload: () => void }) {
  const { devices, limits } = view;
  const { report } = useSettingPatch();
  const [asking, setAsking] = useState<string | null>(null);
  const [running, setRunning] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  /** The row whose revoke was confirmed: where the focus goes once its button is gone or usable again. */
  const acted = useRef<{ id: string; index: number } | null>(null);
  // Looked up on every render: a device that another one revoked meanwhile takes its question with it.
  const asked = devices.find((d) => d.id === asking);

  useEffect(() => {
    const row = acted.current;
    if (!row || running.includes(row.id)) return;
    const stays = devices.findIndex((d) => d.id === row.id);
    // After an answer of success the row is still there until the view was read again.
    if (stays >= 0 && !error) return;
    acted.current = null;
    // Only a focus that was lost with the button is put back.
    if (document.activeElement && document.activeElement !== document.body) return;
    const buttons = box.current?.querySelectorAll("button");
    const next = stays >= 0 ? stays : Math.min(row.index, devices.length - 1);
    (buttons?.[next] ?? box.current?.querySelector<HTMLElement>("p[tabindex]"))?.focus();
  }, [devices, running, error]);

  const revoke = async ({ id, name }: PairedDevice) => {
    setAsking(null);
    setError(null);
    acted.current = { id, index: devices.findIndex((d) => d.id === id) };
    setRunning((r) => [...r, id]);
    try {
      report(done(name, await remoteApi.revokeDevice(id)));
    } catch (e) {
      setError(reason(e));
    } finally {
      setRunning((r) => r.filter((x) => x !== id));
      reload();
    }
  };

  return (
    <GroupCard title="Paired devices" description={`${devices.length} of at most ${limits.devices}.`}>
      <div ref={box}>
        {devices.length === 0 ? (
          <p className="hint" tabIndex={-1}>
            No phone is paired.
          </p>
        ) : (
          <ul className="remote-devices" aria-label="Paired devices">
            {devices.map((d) => (
              <li key={d.id} data-device={d.id}>
                <span className="remote-device-text">
                  <span className="remote-device-name">
                    {d.name} <Badge tone={d.connected ? "ok" : "neutral"}>{d.connected ? "connected" : "not connected"}</Badge>
                  </span>
                  <span className="hint" id={`remote-device-${d.id}`}>
                    Paired {when(d.pairedAt)}. Last seen {when(d.lastSeen)}. Failures: {d.failures}.
                  </span>
                </span>
                <button
                  type="button"
                  className="danger"
                  aria-label={`Revoke ${d.name}`}
                  aria-describedby={`remote-device-${d.id}`}
                  disabled={running.includes(d.id)}
                  onClick={() => setAsking(d.id)}
                >
                  Revoke
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {error && (
        <p className="ui-inline-bad" data-error="revoke" role="alert">
          {error}
        </p>
      )}
      {asked && (
        <Confirm
          title={`Revoke ${asked.name}?`}
          body={`The sessions of ${asked.name} end at once and the work it started is stopped. It has to be paired again to get back in.`}
          confirmLabel="Revoke"
          danger
          onConfirm={() => void revoke(asked)}
          onCancel={() => setAsking(null)}
        />
      )}
    </GroupCard>
  );
}
