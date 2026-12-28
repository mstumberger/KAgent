// The top of the page: what remote access is doing now, in the daemon's words where it gave some.
import { GroupCard } from "../ui";
import type { RemoteView } from "./api";
import { publicWarning, stateSentence } from "./sentences";

export default function StateCard({ view }: { view: RemoteView }) {
  const { settings, gateway, key } = view;
  // With nothing more known the daemon's sentence repeats the state sentence: said once.
  const more = gateway.sentence === "the Gateway is not connected" ? null : gateway.sentence;
  return (
    <GroupCard title="State">
      <p className="remote-state" role="status">
        {stateSentence(view)}
      </p>
      {more && <p className="remote-said">{more}</p>}
      {(gateway.state === "lost" || (gateway.state === "refused" && gateway.status === null)) && (
        <p className="hint">The Gateway is a program of its own, kagent-gateway, put here by KAgent's install script. If it is not installed, nothing can connect.</p>
      )}
      {!key.issued && <p className="hint">There is no Gateway key yet.</p>}
      {settings.mode === "public" && (
        <p className="remote-warning" role="alert">
          {publicWarning(settings.address, settings.port)}
        </p>
      )}
    </GroupCard>
  );
}
