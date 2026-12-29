// Remote access (remote.md sections 3 to 7, ui-settings.md section 28): the state, the settings of the Gateway and its key; pairing
// and the Paired devices are the other page. Everything here is the owner's at this machine; the daemon refuses it to every other caller.
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import LinkRow from "../parts/LinkRow";
import KeyCard from "../remote/KeyCard";
import RemoteRead from "../remote/RemoteRead";
import SettingsForm from "../remote/SettingsForm";
import StateCard from "../remote/StateCard";
import { useRemote } from "../remote/useRemote";
import "../remote/remote.css";

export default function RemoteAccess({ title, description }: SectionProps) {
  const { view, error, reload } = useRemote();
  const phones = view?.devices.length ?? 0;
  return (
    <SectionPage title={title} description={description}>
      <RemoteRead view={view} error={error} reload={reload} />
      {view && (
        <>
          <StateCard view={view} />
          <SettingsForm view={view} reload={reload} />
          <KeyCard view={view} reload={reload} />
          <GroupCard>
            <LinkRow text={`${phones === 0 ? "No phone is paired." : `Paired phones: ${phones}.`}${view.pairing ? " A pairing code is in force." : ""}${view.pairingStopped ? " Pairing was stopped after 5 wrong codes." : ""}`} linkLabel="Paired devices" section="remote-devices" />
          </GroupCard>
        </>
      )}
    </SectionPage>
  );
}
