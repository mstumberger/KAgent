// The Paired devices (remote.md section 7.5): name, when it was paired, when it was last seen, whether it is connected now.
import { Badge, GroupCard } from "../ui";
import { when, type RemoteView } from "./api";

export default function DevicesCard({ view }: { view: RemoteView }) {
  const { devices, limits } = view;
  return (
    <GroupCard title="Paired devices" description={`${devices.length} of at most ${limits.devices}.`}>
      {devices.length === 0 ? (
        <p className="hint">No phone is paired.</p>
      ) : (
        <ul className="remote-devices" aria-label="Paired devices">
          {devices.map((d) => (
            <li key={d.id} data-device={d.id}>
              <span className="remote-device-name">
                {d.name} <Badge tone={d.connected ? "ok" : "neutral"}>{d.connected ? "connected" : "not connected"}</Badge>
              </span>
              <span className="hint">
                Paired {when(d.pairedAt)}. Last seen {when(d.lastSeen)}. Failures: {d.failures}.
              </span>
            </li>
          ))}
        </ul>
      )}
    </GroupCard>
  );
}
