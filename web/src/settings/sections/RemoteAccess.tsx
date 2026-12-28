// Settings -> Remote access (remote.md sections 3 to 7, ui-settings.md section 28): the state, the settings of the Gateway, its key,
// pairing and the Paired devices. Everything here is the owner's at this machine; the daemon refuses it to every other caller.
import type { SectionProps } from "../registry";
import { GroupCard, SectionPage } from "../ui";
import DevicesCard from "../remote/DevicesCard";
import KeyCard from "../remote/KeyCard";
import PairingCard from "../remote/PairingCard";
import SettingsForm from "../remote/SettingsForm";
import StateCard from "../remote/StateCard";
import { useRemote } from "../remote/useRemote";
import "../remote/remote.css";

export default function RemoteAccess({ title, description }: SectionProps) {
  const { view, seq, error, reload } = useRemote();
  return (
    <SectionPage title={title} description={description}>
      {error && (
        <GroupCard>
          <p className="ui-inline-bad" data-error="view" role="alert">
            Remote access could not be read: {error}
          </p>
          <div className="row">
            <button type="button" onClick={() => void reload()}>
              Try again
            </button>
          </div>
        </GroupCard>
      )}
      {!view && !error && <p className="hint">Loading remote access...</p>}
      {view && (
        <>
          <StateCard view={view} />
          <SettingsForm view={view} reload={reload} />
          <KeyCard view={view} reload={reload} />
          <PairingCard view={view} seq={seq} reload={reload} />
          <DevicesCard view={view} reload={reload} />
        </>
      )}
    </SectionPage>
  );
}
