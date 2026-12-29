// Remote access -> Paired devices (remote.md sections 7 and 10.1): pairing a phone and the list. The state of remote access, and the
// warning of mode public, stand here too: they are about what a paired phone can reach. Leaving the page ends the code it made.
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import LinkRow from "../parts/LinkRow";
import DevicesCard from "../remote/DevicesCard";
import PairingCard from "../remote/PairingCard";
import RemoteRead from "../remote/RemoteRead";
import { publicWarning, stateSentence } from "../remote/sentences";
import { useRemote } from "../remote/useRemote";
import "../remote/remote.css";

export default function RemoteDevices({ title, description }: SectionProps) {
  const { view, seq, error, reload } = useRemote();
  return (
    <SectionPage title={title} description={description}>
      <RemoteRead view={view} error={error} reload={reload} />
      {view && (
        <>
          <GroupCard>
            <LinkRow text={`${stateSentence(view)}${view.key.issued ? "" : " There is no Gateway key yet."}`} linkLabel="Remote access" section="remote-access" />
            {view.settings.mode === "public" && (
              <p className="remote-warning" role="alert">
                {publicWarning(view.settings.address, view.settings.port)}
              </p>
            )}
          </GroupCard>
          <PairingCard view={view} seq={seq} reload={reload} />
          <DevicesCard view={view} reload={reload} />
        </>
      )}
    </SectionPage>
  );
}
